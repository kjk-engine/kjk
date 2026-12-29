//! Every command of kjk Studio, with its arguments (plan section 11.4).
//!
//! An AI sends commands as lines, through MCP or through the inbox. Studio
//! runs a line of an AI only when it fits a [`Row`] of this table, and the row
//! says what the command changes ([`Effect`]). The command reference in
//! `docs/modding-sdk/studio/AGENT.md` ([`reference`]) and Studio's typed MCP
//! tools ([`crate::tools`]) are made from the same rows. The approved tests
//! compare the table with the code that runs the commands.
//!
//! How a row writes a command:
//! - `word` is that word.
//! - `<name>` is one word. `<name:n>` is a number, and `<name:i>` is a whole
//!   number of 0 or more.
//! - `<name:a|b>` is one of the words between the bars.
//! - `<name...>` is one word or more.
//! - `[...]` can be left out.

/// What a command changes. The order goes from harmless to refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Effect {
    /// Nothing.
    Reads,
    /// What Studio's window shows, such as the selection and the camera. A
    /// picture counts here too, as `kjk mod preview` does. So an AI takes none
    /// while its access is off or paused.
    View,
    /// The open project in Studio's memory. The player can undo it.
    Edits,
    /// Files on the disk.
    Writes,
    /// Something that only the player decides.
    Player,
}

impl Effect {
    /// The word for the effect in the command reference.
    pub fn word(self) -> &'static str {
        match self {
            Effect::Reads => "reads",
            Effect::View => "view",
            Effect::Edits => "edit",
            Effect::Writes => "disk",
            Effect::Player => "player",
        }
    }
}

/// One command.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    /// How the command is written.
    pub usage: &'static str,
    /// What it does.
    pub text: &'static str,
    pub effect: Effect,
    /// What the Agent log says after the name of the AI, such as `moved {}`.
    /// `{}` is what was selected before the command, and `{new}` is what is
    /// selected after it. An empty text stands for "ran" and the line.
    pub did: &'static str,
}

/// The commands on one subject.
#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub title: &'static str,
    pub about: &'static str,
    /// Whether only `kjk-studio character` has these commands.
    pub character: bool,
    pub rows: &'static [Row],
}

const fn row(effect: Effect, usage: &'static str, did: &'static str, text: &'static str) -> Row {
    Row {
        usage,
        text,
        effect,
        did,
    }
}

const fn reads(usage: &'static str, text: &'static str) -> Row {
    row(Effect::Reads, usage, "", text)
}

const fn view(usage: &'static str, text: &'static str) -> Row {
    row(Effect::View, usage, "", text)
}

const fn edit(usage: &'static str, did: &'static str, text: &'static str) -> Row {
    row(Effect::Edits, usage, did, text)
}

const fn writes(usage: &'static str, did: &'static str, text: &'static str) -> Row {
    row(Effect::Writes, usage, did, text)
}

const fn player(usage: &'static str, text: &'static str) -> Row {
    row(Effect::Player, usage, "", text)
}

const fn group(title: &'static str, about: &'static str, rows: &'static [Row]) -> Group {
    Group {
        title,
        about,
        character: false,
        rows,
    }
}

/// Every command, by subject.
pub static GROUPS: &[Group] = &[
    group(
        "Undo, batches and saving",
        "The edits between `begin` and `end` are one undo step. `studio_run` makes one undo step of its lines by itself, so it needs neither.",
        &[
            view(
                "begin",
                "Starts a batch. When a command of the batch fails, the rest of the batch does not run.",
            ),
            view("end", "Ends the batch."),
            edit(
                "undo",
                "undid the last change",
                "Undoes the last undo step, whoever made it.",
            ),
            edit(
                "redo",
                "redid the last undone change",
                "Redoes the last undone step.",
            ),
            writes(
                "save",
                "saved the project",
                "Checks the project and writes it to the mod's folder.",
            ),
        ],
    ),
    group(
        "Questions",
        "These commands change nothing in the project. The tool `studio_query` returns the answers of the ones that write a file. Through the inbox, the file goes to the link folder.",
        &[
            reads(
                "list",
                "Lists every object, prop, panel, box, lamp, light and room of the level with the command that selects it (`objects.json`).",
            ),
            reads(
                "catalog",
                "Lists the names that a command can add or set: templates, items, scripts, modules, rooms, props, skies, lamps and logic blocks (`catalog.json`).",
            ),
            reads(
                "properties",
                "Lists every item property with its table rows (`properties.json`).",
            ),
            reads(
                "level",
                "Shows the whole level: counts, lights, floor, quests, items, scripts and problems (`level.json`).",
            ),
            reads(
                "floormap [<metres:n>]",
                "Lists places on the walkable floor, `metres` apart, with the rooms and the doorways (`floor.json`). They are 2 metres apart when no number is given.",
            ),
            reads(
                "details <target...>",
                "Shows everything about one thing without selecting it (`details.json`).",
            ),
            reads(
                "conversation <name> show",
                "Shows a conversation of the project with its lines, replies, scripts and links (`conversation.json`).",
            ),
            view(
                "shot [view] [<file>] [<size>]",
                "Takes a picture of the window, or of the view alone with `view`. The file is a name that ends in `.png`, and the size is like `1920x1080`. The picture goes to the link folder.",
            ),
            reads(
                "ground <x:n> <y:n>",
                "Answers the heights of every surface at that place.",
            ),
            reads(
                "floor <x:n> <y:n>",
                "Answers the heights of the walkable floor at that place.",
            ),
            reads(
                "measure <from...> to <to...>",
                "Answers how far two things or places are apart. A place is three numbers.",
            ),
            reads(
                "lamps list",
                "Lists the lamps of the game's rooms that `add lamp` can place (`lamps.json`).",
            ),
            reads(
                "effects list [<text...>]",
                "Lists the effects of Jedi Academy, or the ones whose names have the text (`effects.json`).",
            ),
            reads(
                "item find <text...>",
                "Lists up to 10 items whose name has the text.",
            ),
            reads(
                "item properties <name>",
                "Lists the properties of an item of the project.",
            ),
            reads("quest show <tag>", "Shows a quest and its entries."),
            reads("mod version", "Answers the version of the mod."),
            reads("listen status", "Says what Studio plays now."),
            reads("keys", "Lists the keyboard shortcuts."),
        ],
    ),
    group(
        "Selecting",
        "Most edits change the selected thing. A number counts from 0.",
        &[
            view("select none", "Selects nothing."),
            view("deselect", "Selects nothing."),
            view("select sun", "Selects the sun of the project."),
            view(
                "select entry",
                "Selects the place where the player enters a new map.",
            ),
            view(
                "select more <kind:placeable|creature|door|waypoint|trigger|sound|store|encounter> <index:i>",
                "Selects one more object, by its kind and number.",
            ),
            view("select more <tag>", "Selects one more object, by its tag."),
            view(
                "select <kind:placeable|creature|door|waypoint|trigger|sound|store|encounter> <index:i>",
                "Selects an object by its kind and number.",
            ),
            view(
                "select <kind:prop|panel|box|room|light|fitted|lamp|effect> <index:i>",
                "Selects another thing of the level by its kind and number. `light` is a light that the project placed, and `fitted` is one that the game placed on a lamp.",
            ),
            view("select <tag>", "Selects the first object with the tag."),
        ],
    ),
    group(
        "Moving and copying",
        "Coordinates are metres, and Z is up. A direction is in degrees, counterclockwise from +X.",
        &[
            edit(
                "move <x:n> <y:n> <z:n>",
                "moved {}",
                "Moves the selected thing to a place.",
            ),
            edit(
                "move by <dx:n> <dy:n> <dz:n>",
                "moved {}",
                "Moves everything selected by that much.",
            ),
            edit(
                "nudge <dx:n> <dy:n> <dz:n>",
                "moved {}",
                "Moves the selected thing by that much.",
            ),
            edit(
                "push <metres:n>",
                "moved {}",
                "Moves the selection away from the camera, or nearer with a negative number.",
            ),
            edit(
                "drop",
                "put {} on the floor",
                "Puts the selection on the floor below it.",
            ),
            edit(
                "align",
                "lined up {}",
                "Lines the selected thing up with a thing near it.",
            ),
            edit(
                "snap door",
                "put {} in a doorway",
                "Puts the selected door in the nearest doorway.",
            ),
            edit(
                "seam",
                "joined {} to the next room",
                "Moves the selected room to the edge of the room beside it.",
            ),
            edit(
                "turn <degrees:n>",
                "turned {}",
                "Turns the selected thing to a direction.",
            ),
            edit(
                "turn by <by:n>",
                "turned {}",
                "Turns everything selected by that many degrees.",
            ),
            edit(
                "scale <factor:n>",
                "changed the size of {}",
                "Changes the size of the selected prop, from 0.05 to 20.",
            ),
            edit(
                "size <sx:n> <sy:n> <sz:n>",
                "changed the size of {}",
                "Changes the three sides of the selected box.",
            ),
            edit(
                "resize <sx:n> <sy:n> <sz:n>",
                "changed the size of {}",
                "Changes the three sides of the selected box. Each side is at least 0.02 metres.",
            ),
            edit("duplicate", "copied {}", "Copies everything selected."),
            edit("delete", "deleted {}", "Deletes everything selected."),
            view("copy", "Keeps a copy of the selection for `paste`."),
            writes(
                "copy to <file...>",
                "copied {} to a file",
                "Writes a copy of the selection to a file in the link folder.",
            ),
            edit(
                "paste from <file...>",
                "added {new}",
                "Adds the copy in a file of the link folder or the project.",
            ),
        ],
    ),
    group(
        "Adding things",
        "Without a place, the new thing goes where the camera looks. The new thing is selected.",
        &[
            edit(
                "add <kind:placeable|creature|door|waypoint|trigger|sound|store|encounter> <template> [<x:n> <y:n> <z:n>]",
                "added {new}",
                "Adds an object from a template of the game or of the project.",
            ),
            edit(
                "add prop <source:kotor|ja> <model> <x:n> <y:n> <z:n>",
                "added {new}",
                "Adds a model of KOTOR or of Jedi Academy that does nothing.",
            ),
            edit(
                "prop <model> [<x:n> <y:n> <z:n> [<scale:n>]]",
                "added {new}",
                "Adds a model of Jedi Academy.",
            ),
            edit(
                "kotor-prop <model> [<x:n> <y:n> <z:n> [<scale:n>]]",
                "added {new}",
                "Adds a model of KOTOR.",
            ),
            edit(
                "add room <model> home",
                "added {new}",
                "Adds a room of the game to a new map, where the room is in its own level.",
            ),
            edit(
                "add room <model> [<x:n> <y:n> <z:n>]",
                "added {new}",
                "Adds a room of the game to a new map.",
            ),
            edit(
                "entry [<x:n> <y:n> <z:n>]",
                "moved the entry of the map",
                "Moves the place where the player enters a new map.",
            ),
            edit(
                "add panel <texture> <x:n> <y:n> <z:n>",
                "added {new}",
                "Adds a flat panel with a texture.",
            ),
            edit(
                "panel",
                "added a panel",
                "Adds a panel with the texture of the surface below it.",
            ),
            edit(
                "panel at <x:n> <y:n> <z:n>",
                "added a panel",
                "Adds a panel at a place, with the texture of the surface below it.",
            ),
            edit(
                "panel match",
                "changed the texture of {}",
                "Puts the texture of the surface below the selected panel on it.",
            ),
            edit(
                "panel texture <texture>",
                "changed the texture of {}",
                "Changes the texture of the selected panel.",
            ),
            edit(
                "panel size <sx:n> <sy:n> <sz:n>",
                "changed the size of {}",
                "Changes the three sides of the selected panel.",
            ),
            edit(
                "panel tile <metres:n>",
                "changed the texture of {}",
                "Changes how many metres one copy of the texture covers.",
            ),
            edit(
                "panel offset <u:n> <v:n>",
                "changed the texture of {}",
                "Moves the texture on the selected panel.",
            ),
            edit(
                "panel <texture> <x:n> <y:n> <z:n>",
                "added {new}",
                "Adds a panel with a texture.",
            ),
            edit(
                "add box <x:n> <y:n> <z:n> <sx:n> <sy:n> <sz:n> [<yaw:n> <role:solid|walkable|block|floor>]",
                "added {new}",
                "Adds a collision box with its middle, its three sides, its direction and its role.",
            ),
            edit(
                "box [<x:n> <y:n> <z:n> <sx:n> <sy:n> <sz:n> [<yaw:n>]]",
                "added {new}",
                "Adds a solid collision box.",
            ),
            edit(
                "role <role:solid|walkable|block|floor>",
                "changed {}",
                "Changes what the selected box does.",
            ),
            edit(
                "solid <switch:on|off>",
                "changed {}",
                "Says whether the selected prop or panel stops a character.",
            ),
            edit(
                "add link <kind:jump|drop> <fx:n> <fy:n> <fz:n> <tx:n> <ty:n> <tz:n>",
                "added a way between two floors",
                "Adds a way for characters to jump or drop from one place to another.",
            ),
            edit(
                "navlink remove <index:i>",
                "removed a way between two floors",
                "Removes one of these ways.",
            ),
            edit(
                "navlink <kind:jump|drop> <fx:n> <fy:n> <fz:n> <tx:n> <ty:n> <tz:n>",
                "added a way between two floors",
                "Adds a way for characters to jump or drop from one place to another.",
            ),
            edit(
                "add effect <effect> [<x:n> <y:n> <z:n>]",
                "added {new}",
                "Adds an effect of Jedi Academy, such as smoke.",
            ),
            edit(
                "effect pitch <degrees:n>",
                "changed {}",
                "Tilts the selected effect.",
            ),
            edit(
                "effect every <seconds:n>",
                "changed {}",
                "Changes how often the selected effect plays.",
            ),
            edit(
                "effect file <effect>",
                "changed {}",
                "Changes the selected effect to another one.",
            ),
            edit(
                "remove <kind:prop|panel|box|link|effect|light|lamp|sun> <name>",
                "removed a thing of another mod",
                "Removes a thing that a mod below this one in the profile added to the level.",
            ),
        ],
    ),
    group(
        "Lights",
        "A colour is three numbers from 0 to 1: red, green and blue.",
        &[
            edit(
                "add light <x:n> <y:n> <z:n> <r:n> <g:n> <b:n> <radius:n>",
                "added {new}",
                "Adds a light that shines in every direction.",
            ),
            edit(
                "add light <shape:point|spot|panel|strip> [<x:n> <y:n> <z:n>]",
                "added {new}",
                "Adds a light with a shape.",
            ),
            edit(
                "light copy",
                "copied {}",
                "Copies the selected light of the game into the project.",
            ),
            edit(
                "light colour <r:n> <g:n> <b:n>",
                "changed the colour of {}",
                "Changes the colour of the selected light.",
            ),
            edit(
                "light radius <metres:n>",
                "changed {}",
                "Changes how far the selected light reaches.",
            ),
            edit(
                "light cone <cone:n>",
                "changed {}",
                "Changes how wide the selected spot light is. 0 makes it shine in every direction.",
            ),
            edit(
                "light strip <half:n>",
                "changed {}",
                "Makes the selected light a line. The number is half of its length in metres.",
            ),
            edit(
                "light reason <text...>",
                "changed the note of {}",
                "Changes the note of the selected light.",
            ),
            view(
                "light view <view:game|live|lamps|baked> [<folder...>]",
                "Picks the light that the view shows. `baked` can name the folder of a bake.",
            ),
            view(
                "lights <switch:on|off>",
                "Shows or hides the lights in the view.",
            ),
            edit(
                "lights own <switch:on|off>",
                "changed whose lights the level has",
                "Says whether the project's lights replace the lights of the game.",
            ),
            edit(
                "add lamp <model> [<x:n> <y:n> <z:n>]",
                "added {new}",
                "Adds a lamp with a whole model.",
            ),
            edit(
                "add lamp <model> <mesh> [<x:n> <y:n> <z:n>]",
                "added {new}",
                "Adds a lamp with one part of a model.",
            ),
            edit(
                "lamp kind <kind:room|placeable>",
                "changed {}",
                "Says whether the selected lamp hangs on the room or stands as an object.",
            ),
            edit(
                "lamp pitch <degrees:n>",
                "changed {}",
                "Tilts the selected lamp.",
            ),
            edit(
                "lamp roll <degrees:n>",
                "changed {}",
                "Rolls the selected lamp.",
            ),
            edit(
                "lamp reason <text...>",
                "changed the note of {}",
                "Changes the note of the selected lamp.",
            ),
            edit("sun add", "added a sun", "Adds a sun to the project."),
            edit(
                "sun bearing <degrees:n>",
                "changed the sun",
                "Changes the direction in which the sun stands.",
            ),
            edit(
                "sun height <degrees:n>",
                "changed the sun",
                "Changes how high the sun stands.",
            ),
            edit(
                "sun colour <r:n> <g:n> <b:n>",
                "changed the sun",
                "Changes the colour of the sun.",
            ),
            edit(
                "sun multiplier <factor:n>",
                "changed the sun",
                "Changes how bright the sun is.",
            ),
            edit(
                "sun radius <metres:n>",
                "changed the sun",
                "Changes how far the sun reaches.",
            ),
            edit(
                "sun <x:n> <y:n> <z:n> <r:n> <g:n> <b:n> <multiplier:n> <radius:n>",
                "changed the sun",
                "Sets the whole sun.",
            ),
            edit(
                "sun game",
                "took the project's sun away",
                "Takes the project's sun away. The level has the game's sun again.",
            ),
            edit(
                "sun reset",
                "took the project's sun away",
                "Takes the project's sun away. The level has the game's sun again.",
            ),
            edit(
                "kind strength <factor:n>",
                "changed a kind of lamp",
                "Changes how bright every lamp of the selected kind is.",
            ),
            edit(
                "kind reach <metres:n>",
                "changed a kind of lamp",
                "Changes how far every lamp of the selected kind reaches.",
            ),
            edit(
                "kind colour <r:n> <g:n> <b:n>",
                "changed a kind of lamp",
                "Changes the colour of every lamp of the selected kind.",
            ),
            edit(
                "kind cone <cone:n>",
                "changed a kind of lamp",
                "Changes how wide every lamp of the selected kind shines.",
            ),
            edit(
                "kind lamp <switch:on|off>",
                "changed a kind of lamp",
                "Says whether the selected kind shines at all.",
            ),
            edit(
                "kind reason <text...>",
                "changed a kind of lamp",
                "Changes the note of the selected kind.",
            ),
            edit(
                "level <room> <level>",
                "changed the light of a room",
                "Changes how bright a room is in a bake. `none` takes the number away.",
            ),
            writes(
                "bake",
                "started a bake",
                "Saves the project and bakes the lightmaps of the level. This can take several minutes.",
            ),
            writes(
                "bake renew",
                "started a bake",
                "Does the same as `bake`, and then keeps the bake in the project.",
            ),
            writes(
                "bake keep",
                "kept the bake in the project",
                "Copies the bake that the view shows into the project.",
            ),
            writes(
                "bake drop",
                "removed the bake of the project",
                "Removes the bake from the project.",
            ),
            view(
                "bake compare",
                "Shows the bake before the newest one, or the newest one again.",
            ),
        ],
    ),
    group(
        "Objects",
        "These commands change the template of the selected object. `-` takes a script, a conversation or an item away.",
        &[
            edit(
                "tag <tag>",
                "changed the tag of {}",
                "Changes the tag, with which scripts find the object.",
            ),
            edit(
                "name <field> <text...>",
                "changed the name of {}",
                "Changes a name or a text, such as `FirstName` or `Description`.",
            ),
            edit(
                "number <field> <value:n>",
                "changed {}",
                "Changes a number, such as `MaxHitPoints`.",
            ),
            edit(
                "flag <flag:useable|inventory> <switch:on|off>",
                "changed {}",
                "Says whether a placeable can be used, or whether it has items.",
            ),
            edit(
                "talk <conversation>",
                "changed the conversation of {}",
                "Changes the conversation of the object.",
            ),
            edit(
                "class <place:i> -",
                "changed the classes of {}",
                "Takes a class of the creature away.",
            ),
            edit(
                "class <place:i> <row:i> <levels:i>",
                "changed the classes of {}",
                "Changes a class of the creature and its levels.",
            ),
            edit(
                "feat <row:i> <switch:on|off>",
                "changed the feats of {}",
                "Adds a feat to the creature or takes it away.",
            ),
            edit(
                "power <class:i> <row:i> <switch:on|off>",
                "changed the powers of {}",
                "Adds a Force power to the creature or takes it away.",
            ),
            edit(
                "skill <place:i> <rank:i>",
                "changed the skills of {}",
                "Changes the rank of a skill.",
            ),
            edit(
                "equip <slot> <item>",
                "changed what {} wears",
                "Puts an item into a slot of the creature, such as `right_hand`.",
            ),
            edit(
                "fights like <template>",
                "changed how {} fights",
                "Copies the classes, feats, attributes and hit points of another creature to this one.",
            ),
            edit(
                "item add <item>",
                "gave {} an item",
                "Adds an item to the object.",
            ),
            edit(
                "item give <item>",
                "gave {} an item",
                "Adds an item to the object, and makes a placeable a container first.",
            ),
            edit(
                "item remove <place:i>",
                "took an item from {}",
                "Takes an item away.",
            ),
            edit(
                "item <place:i> <flag:drops|infinite> <switch:on|off>",
                "changed an item of {}",
                "Says whether the creature drops the item, or whether the store never runs out of it.",
            ),
            edit(
                "spawn <place:i> -",
                "changed the creatures of {}",
                "Takes a creature of the encounter away.",
            ),
            edit(
                "spawn <place:i> <template> <cr:n> [single]",
                "changed the creatures of {}",
                "Changes a creature of the encounter. `single` lets it appear once.",
            ),
            edit(
                "spawnpoint add <x:n> <y:n> <z:n> [<facing:n>]",
                "changed {}",
                "Adds a place where the encounter's creatures appear.",
            ),
            edit(
                "spawnpoint remove <place:i>",
                "changed {}",
                "Removes one of these places.",
            ),
            edit(
                "outline <points...>",
                "changed the outline of {}",
                "Changes the outline of a trigger or an encounter. It is three points or more, with X and Y for each.",
            ),
            edit(
                "blocks <event> clear",
                "changed what {} does",
                "Removes the logic blocks of an event.",
            ),
            edit(
                "blocks <event> remove <place:i>",
                "changed what {} does",
                "Removes one logic block. The first one is 1.",
            ),
            edit(
                "blocks <event> add <block> [<values...>]",
                "changed what {} does",
                "Adds a logic block to an event. The catalog lists the blocks and their values.",
            ),
            edit(
                "link none",
                "changed where {} leads",
                "Makes the door or the trigger lead nowhere.",
            ),
            edit(
                "link <module> [<tag>]",
                "changed where {} leads",
                "Makes the door or the trigger lead to another level, and to the waypoint or door with the tag.",
            ),
            edit(
                "entrance drop <area>",
                "removed the changes to another level",
                "Removes the project's changes to another level.",
            ),
            edit(
                "entrance add <module> <template> <x:n> <y:n> <z:n> [<tag...>]",
                "added a way in from another level",
                "Adds a trigger to another level that leads into this one.",
            ),
            edit(
                "entrance <module> <kind> <index> [<tag>]",
                "changed a way in from another level",
                "Makes a door or a trigger of another level lead into this one.",
            ),
        ],
    ),
    group(
        "Items and quests",
        "The project's own items are copies of items of the game. The project's quests are in `records/quests.rec.toml`.",
        &[
            edit(
                "item new <name> <base>",
                "made an item",
                "Makes an item as a copy of another one.",
            ),
            edit(
                "item name <name> <text...>",
                "changed an item",
                "Changes the name that the game shows.",
            ),
            edit(
                "item text <name> <text...>",
                "changed an item",
                "Changes the description that the game shows.",
            ),
            edit(
                "item tag <name> <tag>",
                "changed an item",
                "Changes the tag of an item.",
            ),
            edit(
                "item number <name> <field> <value:n>",
                "changed an item",
                "Changes a number of an item, such as `Cost`.",
            ),
            edit(
                "item drop <name>",
                "removed an item",
                "Removes an item of the project.",
            ),
            edit(
                "item property <name> add <row:i> <subtype:i> <value:i> [<param:i>]",
                "changed an item",
                "Adds a property to an item. `properties` lists the rows.",
            ),
            edit(
                "item property <name> remove <place:i>",
                "changed an item",
                "Removes a property of an item.",
            ),
            edit(
                "item property <name> clear",
                "changed an item",
                "Removes every property of an item.",
            ),
            edit(
                "quest new <tag> <name...>",
                "made a quest",
                "Makes a quest.",
            ),
            edit(
                "quest entry <tag> <number:i> [<text...>]",
                "changed a quest",
                "Writes an entry of a quest.",
            ),
            edit(
                "quest end <tag> <number:i> [<text...>]",
                "changed a quest",
                "Writes an entry that ends the quest.",
            ),
            edit(
                "quest drop <tag>",
                "removed a quest",
                "Removes a quest of the project.",
            ),
            edit(
                "quest script <tag> <number:i>",
                "made a script",
                "Makes a script that sets the quest to the entry.",
            ),
        ],
    ),
    group(
        "Conversations",
        "`line N` is what the owner says, and `reply N` is what the player can answer. A link is `start I`, `line N I` or `reply N I`, where I is its place in that list.",
        &[
            edit(
                "conversation new <name>",
                "made a conversation",
                "Makes an empty conversation.",
            ),
            edit(
                "conversation copy <name>",
                "copied a conversation of the game",
                "Copies a conversation of the game into the project.",
            ),
            edit(
                "conversation drop <name>",
                "removed a conversation",
                "Removes a conversation of the project.",
            ),
            writes(
                "conversation try <name> <tag> [<replies...>]",
                "tried a conversation",
                "Saves the project and plays the conversation without a window. The numbers are the replies that the player picks.",
            ),
            edit(
                "conversation <name> say start <text...>",
                "wrote a line of a conversation",
                "Adds a line with which the conversation starts.",
            ),
            edit(
                "conversation <name> say <side:line|reply> <number:i> <text...>",
                "wrote a line of a conversation",
                "Adds a reply to a line, or the line that answers a reply.",
            ),
            edit(
                "conversation <name> replies line <number:i> <texts...>",
                "wrote replies of a conversation",
                "Adds several replies to a line. Each text is in double quotes.",
            ),
            edit(
                "conversation <name> lead line <to:i> from <replies...>",
                "changed a conversation",
                "Makes several replies lead to one line.",
            ),
            edit(
                "conversation <name> check <link...> none",
                "changed a conversation",
                "Takes the skill check of a link away.",
            ),
            edit(
                "conversation <name> check <link...> <skill> <score:i> [<cost:i>]",
                "changed a conversation",
                "Adds a skill check to a link. The cost is a number of items.",
            ),
            edit(
                "conversation <name> script <side:line|reply> <number:i> <script>",
                "changed a conversation",
                "Runs a script when the line is said.",
            ),
            edit(
                "conversation <name> quest <side:line|reply> <number:i> <quest> <entry:i>",
                "changed a conversation",
                "Sets a quest to an entry when the line is said.",
            ),
            edit(
                "conversation <name> condition <link...> <script>",
                "changed a conversation",
                "Shows a line only when the script answers yes.",
            ),
            edit(
                "conversation <name> add [<side:line|reply> <number:i>]",
                "changed a conversation",
                "Adds an empty line.",
            ),
            edit(
                "conversation <name> text <side:line|reply> <number:i> [<text...>]",
                "changed a conversation",
                "Changes the text of a line.",
            ),
            edit(
                "conversation <name> speaker <side:line|reply> <number:i> <tag>",
                "changed a conversation",
                "Changes who says the line.",
            ),
            edit(
                "conversation <name> listener <side:line|reply> <number:i> <tag>",
                "changed a conversation",
                "Changes who the line is said to.",
            ),
            edit(
                "conversation <name> link start <to:i>",
                "changed a conversation",
                "Makes the conversation start at an existing line.",
            ),
            edit(
                "conversation <name> link <side:line|reply> <number:i> <to:i>",
                "changed a conversation",
                "Links a line to an existing reply, or a reply to an existing line.",
            ),
            edit(
                "conversation <name> unlink <link...>",
                "changed a conversation",
                "Removes a link.",
            ),
            edit(
                "conversation <name> up <link...>",
                "changed a conversation",
                "Moves a link up in its list.",
            ),
            edit(
                "conversation <name> down <link...>",
                "changed a conversation",
                "Moves a link down in its list.",
            ),
            edit(
                "conversation <name> delete <side:line|reply> <number:i>",
                "changed a conversation",
                "Deletes a line.",
            ),
            edit(
                "conversation <name> end <script>",
                "changed a conversation",
                "Runs a script when the conversation ends.",
            ),
            edit(
                "conversation <name> abort <script>",
                "changed a conversation",
                "Runs a script when the player leaves the conversation early.",
            ),
            edit(
                "conversation <name> screen <screen:talk|computer|rakatan>",
                "changed a conversation",
                "Picks the screen on which the conversation shows.",
            ),
        ],
    ),
    group(
        "Scripts",
        "A script is a file `override/<name>.nss` of the project.",
        &[
            edit(
                "script text <name> <file...>",
                "wrote the script",
                "Takes the text of a script from a file in the link folder or in the project.",
            ),
            edit(
                "script new <name> [conditional]",
                "made a script",
                "Makes a script. `conditional` makes one that answers yes or no.",
            ),
            view("script edit <name>", "Opens a script in the window."),
            writes(
                "script write",
                "saved the scripts",
                "Writes the changed scripts to the project.",
            ),
            writes(
                "script compile",
                "compiled the scripts",
                "Writes the changed scripts and compiles them.",
            ),
            writes(
                "script <how:try|debug> <name> [<tag...>]",
                "tried a script",
                "Saves the project and runs the script without a window, on the object with the tag.",
            ),
            edit(
                "script <event> <script>",
                "changed what {} does",
                "Runs a script on an event of the selected object, such as `OnUsed`.",
            ),
            edit(
                "draft clear <name>",
                "threw a script draft away",
                "Throws away the changes of a script that were not saved.",
            ),
            edit(
                "draft <name> <source...>",
                "wrote the script",
                "Changes the text of a script to the rest of the line.",
            ),
        ],
    ),
    group(
        "The area",
        "These commands change the whole level. `-` takes a script away.",
        &[
            edit(
                "area music <when:day|night|battle> <row:i>",
                "changed the music of the area",
                "Changes the music to a row of `ambientmusic.2da`.",
            ),
            edit(
                "area ambience <when:day|night> <row:i>",
                "changed the sound of the area",
                "Changes the background sound to a row of `ambientsound.2da`.",
            ),
            edit(
                "area volume <when:day|night> <volume:i>",
                "changed the sound of the area",
                "Changes how loud the background sound is, from 0 to 127.",
            ),
            edit(
                "area fog <switch:on|off>",
                "changed the fog of the area",
                "Turns the fog on or off.",
            ),
            edit(
                "area fog <near:n> <far:n>",
                "changed the fog of the area",
                "Changes where the fog begins and ends.",
            ),
            edit(
                "area fog colour <r:n> <g:n> <b:n>",
                "changed the fog of the area",
                "Changes the colour of the fog.",
            ),
            edit(
                "area ambient <r:n> <g:n> <b:n>",
                "changed the light of the area",
                "Changes the colour of the light on characters.",
            ),
            edit(
                "area module script <event> <script>",
                "changed a script of the module",
                "Runs a script on an event of a new map's module.",
            ),
            edit(
                "area script <event> <script>",
                "changed a script of the area",
                "Runs a script on an event of the area, such as `OnEnter`.",
            ),
            edit(
                "area weather <weather:rain|snow|lightning> <chance:i>",
                "changed the weather of the area",
                "Changes how likely the weather is, from 0 to 100.",
            ),
            edit(
                "area wind <power:i>",
                "changed the weather of the area",
                "Changes the wind, from 0 to 2.",
            ),
            edit(
                "area indoors <switch:on|off>",
                "changed the weather of the area",
                "Says whether the area is indoors.",
            ),
            edit(
                "area dry <room> <switch:on|off>",
                "changed the weather of the area",
                "Says whether a room stays dry in the rain.",
            ),
            edit(
                "area echo <room> <kind>",
                "changed the echo of the area",
                "Changes how a room echoes: a room type from 0 to 23, a row of `soundeax.2da`. `none` for the type removes it, which is the same as type 0. `all` for the room changes every room of the level.",
            ),
            edit(
                "area sky <sky>",
                "changed the sky of the area",
                "Picks a sky of Jedi Academy. `none` takes it away.",
            ),
        ],
    ),
    group(
        "Testing",
        "`play`, `play here`, `walk`, `walk here`, `audit`, `mod version` and `export` save the project first. The commands that start the game open it in its own window.",
        &[
            writes(
                "play",
                "started the game",
                "Starts the game at the entry of the level.",
            ),
            writes(
                "play here",
                "started the game",
                "Starts the game where the camera is.",
            ),
            writes(
                "play lighting <lighting>",
                "changed the lighting of test play",
                "Picks the lighting of test play: `options`, `classic`, `enhanced` or `baked`.",
            ),
            writes(
                "play profile <profile>",
                "changed the mods of test play",
                "Picks the mods of test play: `--active` for the profile that the player plays with, `--game` for the game alone, or the name of another profile, such as `default-k1`. The words `active` and `game` mean the same when no profile has that name.",
            ),
            writes(
                "walk",
                "started the game",
                "Starts a walk through the level without fights.",
            ),
            writes(
                "walk here",
                "started the game",
                "Starts the walk where the camera is.",
            ),
            writes(
                "audit",
                "checked where characters can fall out",
                "Checks whether a character can leave the level through its walls.",
            ),
            writes(
                "mod version <version>",
                "changed the version of the mod",
                "Changes the version of the mod.",
            ),
            writes(
                "export [<file...>]",
                "packed the mod",
                "Packs the mod into a `.kjkmod` file in kjk Studio's folder `exports`. Only automated command-line runs need this command. The game and the mod manager use the mod's folder.",
            ),
            writes(
                "recover write",
                "wrote a recovery copy",
                "Writes the copy that Studio offers after a crash.",
            ),
        ],
    ),
    group(
        "Levels and projects",
        "When the project has unsaved changes, Studio asks the player first. Only the player answers.",
        &[
            row(
                Effect::View,
                "ui file open [<project>]",
                "opened another project",
                "Opens another project of My mods, by its name or its folder, or shows the list of projects.",
            ),
            row(
                Effect::View,
                "ui file level <module>",
                "opened another level",
                "Opens another level of the project. A level of the game that the project does not have yet is added to the project and written to the mod's folder. When the player chose Ask first, an AI only opens the levels that the project has.",
            ),
            writes(
                "ui file new <name>",
                "made a new map",
                "Makes a new map and opens it.",
            ),
            row(
                Effect::View,
                "ui quit",
                "closed kjk Studio",
                "Closes Studio.",
            ),
            view(
                "reload",
                "Reads the files of the project again and draws them.",
            ),
            player(
                "ui mods",
                "Opens the kjk launcher on the mods of test play.",
            ),
        ],
    ),
    group(
        "The view",
        "These commands change what the player sees in the window, and nothing in the project.",
        &[
            view(
                "camera <x:n> <y:n> <z:n> <yaw:n> <pitch:n>",
                "Moves the camera to a place, with a direction and a tilt in degrees.",
            ),
            view("frame", "Moves the camera in front of the selection."),
            view(
                "pick <x:n> <y:n>",
                "Clicks on a point of the view, in pixels.",
            ),
            view(
                "viewer <switch:on|off|toggle>",
                "Shows only the view, without panels and markers.",
            ),
            view(
                "markers <kind:all|placeable|creature|door|waypoint|trigger|sound|store|encounter> <switch:on|off>",
                "Shows or hides the markers of a kind of object.",
            ),
            view("nav <switch:on|off>", "Shows or hides the walkable floor."),
            view("collision <switch:on|off>", "Shows or hides the collision."),
            view(
                "echo <switch:on|off>",
                "Shows or hides the echo of the rooms, a colour for each kind of room.",
            ),
            view(
                "carry <switch:on|off>",
                "Shows or hides how loud the selected sound object is on every part of the floor.",
            ),
            view("listen stop", "Stops the sound that Studio plays."),
            view(
                "listen music <when:day|night|battle>",
                "Plays the music of the area.",
            ),
            view(
                "listen ambience <when:day|night>",
                "Plays the background sound of the area.",
            ),
            view("listen sound <template>", "Plays a sound object."),
            view("listen [selected]", "Plays the selected sound object."),
            view(
                "listener <x> <y> <z>",
                "Puts a listener in the level, whose ear is at this place.",
            ),
            view(
                "listener here",
                "Puts the listener where the view's camera is.",
            ),
            view("listener off", "Takes the listener out of the level."),
            view(
                "listener doors <doors:open|closed>",
                "Opens the doors for the listener, or leaves them as the level starts.",
            ),
            view(
                "listener all <switch:on|off>",
                "Shows a line from the listener to every sound in earshot.",
            ),
            view(
                "listener facing <degrees:n>",
                "Turns the listener this way, as the facing of an object.",
            ),
            view(
                "listener facing view",
                "Turns the listener as the view turns.",
            ),
            view(
                "listener play <switch:on|off>",
                "Plays every sound object as the listener hears it.",
            ),
            view(
                "listener headphones <switch:on|off>",
                "Places sounds for headphones, or for speakers.",
            ),
            view(
                "ui workspace <workspace:scene|scripts|agent>",
                "Picks the workspace.",
            ),
            view(
                "ui tool <tool:select|move|rotate|scale|measure|listen>",
                "Picks the tool of the mouse.",
            ),
            view(
                "ui tab <tab:rooms|placeables|creatures|doors|props|kotor-props|shapes|waypoints|triggers|sounds|stores|encounters|lights|lamps|effects>",
                "Picks the tab of the asset list.",
            ),
            view("ui search [<text...>]", "Searches the asset list."),
            view(
                "ui elsewhere <switch:on|off>",
                "Shows the templates of other levels in the asset list.",
            ),
            view(
                "ui find [<text...>]",
                "Searches the list of the level's things.",
            ),
            view("ui snap <switch:on|off>", "Turns snapping on or off."),
            view(
                "ui levels <switch:on|off>",
                "Shows the light level of each room.",
            ),
            view(
                "ui problems <switch:on|off>",
                "Shows or hides the Problems panel.",
            ),
            view(
                "ui problem <number:i>",
                "Goes to the place of a problem of the Problems panel. The first one is 1.",
            ),
            view(
                "ui blocks [<event>]",
                "Opens the logic blocks of an event of the selected object, or closes them.",
            ),
            view(
                "ui adventure [off]",
                "Opens or closes the window with items and quests.",
            ),
            view(
                "ui conversation select <side:line|reply> <number:i>",
                "Selects a line in the conversation window.",
            ),
            view(
                "ui conversation [<name>]",
                "Opens a conversation, or closes the window.",
            ),
            view(
                "ui view window <switch:on|off>",
                "Shows the script viewer in a window of its own.",
            ),
            view(
                "ui view tab <tab:source|summary|listing|try|debug>",
                "Picks the tab of the script viewer.",
            ),
            view(
                "ui view [<script>]",
                "Opens a script in the viewer, or closes it.",
            ),
            view(
                "ui debug <number:i>",
                "Shows one stop of the last debug run.",
            ),
            view(
                "ui break <script> <line:i>",
                "Adds or removes a breakpoint.",
            ),
            view(
                "ui way_in <module> [<tag>]",
                "Picks the level in the window for ways in.",
            ),
            view(
                "ui keys [off]",
                "Opens or closes the window with the keyboard shortcuts.",
            ),
            view("ui link off", "Turns AI access off."),
        ],
    ),
    group(
        "Only for the player",
        "Studio refuses these commands from an AI in every mode. The player uses Studio's window for them.",
        &[
            player(
                "ui confirm <answer:save|discard|cancel>",
                "Answers the question about unsaved changes.",
            ),
            player("ui link on", "Turns AI access on."),
            player(
                "recover",
                "Restores the recovery copy that kjk Studio offers after a crash.",
            ),
            player("recover discard", "Deletes the recovery copy."),
            player(
                "keys set <action> <keys...>",
                "Changes a keyboard shortcut.",
            ),
            player("keys clear <action>", "Removes a keyboard shortcut."),
            player(
                "keys reset [<action>]",
                "Resets the keyboard shortcuts to their defaults.",
            ),
        ],
    ),
    Group {
        character: true,
        ..group(
            "The character preview",
            "Only `kjk-studio character` has these commands.",
            &[
                view(
                    "camera preset <name>",
                    "Moves the camera to a fixed place, such as `face`.",
                ),
                view(
                    "lighting <mode>",
                    "Picks the light: `enhanced`, `classic` or `baked`.",
                ),
                view(
                    "light_yaw <degrees:n>",
                    "Turns the light around the character.",
                ),
                view(
                    "stage <name> [<place...>]",
                    "Picks the place where the character stands.",
                ),
                view(
                    "character <part:mannequin|appearance|body|body_tex|head|head_tex|armor|headgear|rhand|lhand> <value>",
                    "Changes a part of the character.",
                ),
                view(
                    "character compare <switch:on|off>",
                    "Shows the character of the original game next to this one.",
                ),
                view(
                    "character hook <node> <model>",
                    "Puts a model on a node of the character.",
                ),
                view(
                    "clip <name> [<how...>]",
                    "Plays an animation. `play`, `pause` and `speed` control it.",
                ),
                view(
                    "talk <voice> [<how...>]",
                    "Moves the lips to a voice file. `off` stops it.",
                ),
                view(
                    "speech coarticulation <switch:on|off>",
                    "Changes how the lips move between sounds.",
                ),
                view(
                    "eyelids <gain:n> <degrees:n>",
                    "Changes how the eyelids move.",
                ),
                view(
                    "physics <what:on|off|reset>",
                    "Turns the movement of the cloth on or off, or starts it again.",
                ),
                view("physics wind <force:n>", "Adds wind."),
                view(
                    "physics impulse <push:spin|hop|shake>",
                    "Moves the character once, so that the cloth swings.",
                ),
                view(
                    "debug <what:off|wireframe|bones|dangly|capsules>",
                    "Shows the wireframe, the bones, the cloth or the collision capsules. `off` hides them.",
                ),
                view(
                    "debug channel <channel:albedo|normal|roughness|metalness|cavity|coat>",
                    "Shows one channel of the picture.",
                ),
                view(
                    "camera fov <degrees:n>",
                    "Sets how wide the camera sees, from 12 to 90 degrees.",
                ),
                view("light_set <name>", "Picks a set of lights."),
                view(
                    "light_set load <file...>",
                    "Reads sets of lights from a file.",
                ),
                view(
                    "lod <level:high|med|medium|low|lod0|lod1|lod2|auto>",
                    "Picks the detail level of the character. `lod0` is high, `lod1` is medium and `lod2` is low.",
                ),
                view(
                    "character lod <level:high|med|medium|low|lod0|lod1|lod2|auto>",
                    "Does the same as `lod`.",
                ),
                reads(
                    "repro",
                    "Answers one line that describes the character, the camera and the light.",
                ),
                reads("repro copy", "Does the same as `repro`."),
                view(
                    "repro apply <line...>",
                    "Shows what a line of `repro` describes.",
                ),
                view(
                    "shot triptych [<picture...>]",
                    "Takes a picture of the character from 3 angles. It takes a file of the link folder that ends in .png and a size, both optional.",
                ),
                view(
                    "film <job>",
                    "Makes a film from a job, which is a JSON file of the link folder. The commands of the job cannot write files.",
                ),
                view(
                    "clip reel [<which>]",
                    "Plays a row of animations. It takes `action`, `move`, `saber`, `emote`, `next`, `prev` or `stop`.",
                ),
                view(
                    "face <what:control|emotion> <name> [<amount...>]",
                    "Moves one control of the face or shows an emotion, with a strength from 0 to 1 and a time in seconds.",
                ),
                view(
                    "face <what:clear|run>",
                    "Lets go of the face, or lets its clock run again.",
                ),
                view(
                    "face look <where...>",
                    "Turns the eyes to `viewer`, to a point or to nothing with `off`. A last number says how much of the way the head turns.",
                ),
                view(
                    "face step <seconds:n>",
                    "Stops the clock of the face and moves it on by hand.",
                ),
                view(
                    "face take <file>",
                    "Plays a performance, which is a JSON file of the link folder. `off` stops it.",
                ),
                view(
                    "face life <switch:on|off>",
                    "Turns the small movements of a living face on or off.",
                ),
                view(
                    "face <what:blink|saccades|lids> <amount:n>",
                    "Changes how strong a small movement of the face is.",
                ),
                reads(
                    "face <what:list|status|help>",
                    "Answers the names of the controls and emotions, what the face does, or the forms of the command.",
                ),
                view(
                    "debug <what:diffuse|specular|skin_mask|roughness|cavity|tangent_rejected|final_normal|clay|shadows>",
                    "Shows one part of the shading.",
                ),
                view(
                    "debug <what:self_shadow|studio_ibl> <switch:on|off>",
                    "Turns the shadows of the character on itself or the light of the studio around it on or off.",
                ),
                reads(
                    "char controls",
                    "Writes the settings of the older character builder to char_controls.json.",
                ),
                edit(
                    "char preset <name>",
                    "changed the character",
                    "Picks a preset of the older character builder.",
                ),
                edit(
                    "char set <setting> <value>",
                    "changed the character",
                    "Changes a setting of the older character builder.",
                ),
                edit(
                    "char mhr <file>",
                    "changed the character",
                    "Picks the file with the body shapes for `char export`.",
                ),
                edit(
                    "char equip <kind> [<hair>]",
                    "changed the character",
                    "Picks a robe, armor or nothing for `char export`.",
                ),
                writes(
                    "char export <folder> [<file>]",
                    "exported the character",
                    "Writes the character of the older builder as a mod into a folder.",
                ),
                reads("mpfb status", "Answers the state of the body builder."),
                edit(
                    "mpfb <what:set|target|skin|style> <name> <value>",
                    "changed the character",
                    "Changes a value of the body, its skin or its style.",
                ),
                edit(
                    "mpfb underwear <style:athletic|none> [<color>]",
                    "changed the character",
                    "Changes the underwear.",
                ),
                edit(
                    "mpfb chest_fit <fit:natural|supported|compressed>",
                    "changed the character",
                    "Changes how the clothes hold the chest.",
                ),
                view(
                    "mpfb physics <how> [<values...>]",
                    "Changes how the soft parts of the body move.",
                ),
                writes(
                    "mpfb <what:apply|bake>",
                    "built the body",
                    "Builds the body with Blender and writes it into the mod. `bake` also makes the detail levels.",
                ),
                edit(
                    "mpfb reset",
                    "changed the character",
                    "Puts the body back to its first state.",
                ),
                writes(
                    "mpfb save <file>",
                    "saved the body",
                    "Writes the values of the body to a file.",
                ),
                edit(
                    "mpfb load <file>",
                    "changed the character",
                    "Reads the values of the body from a file.",
                ),
                reads(
                    "character sliders [<tab:face|body>]",
                    "Lists the sliders with their values.",
                ),
                reads("character slider <id>", "Answers the value of a slider."),
                edit(
                    "character slider <id> <value:n>",
                    "changed the character",
                    "Moves a slider.",
                ),
                view(
                    "character beyond <switch:on|off>",
                    "Lets the sliders go beyond natural values, or not.",
                ),
                edit(
                    "character reset <what...>",
                    "changed the character",
                    "Resets `all`, `shape`, `look`, `skin`, `face`, `body` or a group of sliders.",
                ),
                edit(
                    "character shape <face> <weight:n>",
                    "changed the character",
                    "Mixes a finished face into the character.",
                ),
                edit(
                    "character region <region> <face> <weight:n>",
                    "changed the character",
                    "Mixes a finished face into one region.",
                ),
                edit(
                    "character region <region> reset",
                    "changed the character",
                    "Lets a region follow the whole face again.",
                ),
                edit(
                    "character preset <id>",
                    "changed the character",
                    "Picks a finished character.",
                ),
                edit(
                    "character random <seed:i> [<how...>]",
                    "changed the character",
                    "Makes a random face or body. It takes a strength and `face` or `body`.",
                ),
                view(
                    "character lock <group...> <switch:on|off>",
                    "Keeps a group of sliders as it is when a random character is made.",
                ),
                edit(
                    "character <part:hair|beard> <style>",
                    "changed the character",
                    "Picks a style of hair or beard. `none` takes it away.",
                ),
                edit(
                    "character <part:eye|brow|lash> <picture>",
                    "changed the character",
                    "Picks a picture for the eyes, the brows or the lashes.",
                ),
                edit(
                    "character underwear <color:charcoal|navy|burgundy|olive|sand>",
                    "changed the character",
                    "Picks the colour of the underwear.",
                ),
                edit(
                    "character fit <fit:supported|natural|compressed>",
                    "changed the character",
                    "Changes how the underwear holds the chest.",
                ),
                edit(
                    "character color <part> <color...>",
                    "changed the character",
                    "Paints a part with a colour name or 3 numbers.",
                ),
                edit(
                    "character key <part> <key> <values...>",
                    "changed the character",
                    "Changes a material key of a part. `reset` takes the change away.",
                ),
                edit(
                    "character tone <color...>",
                    "changed the character",
                    "Changes the tone of the skin with a colour name or 3 numbers.",
                ),
                edit(
                    "character pores <depth:n>",
                    "changed the character",
                    "Changes how deep the pores are, from 0 to 1.5.",
                ),
                edit(
                    "character layer <name> <amount> [<color...>]",
                    "changed the character",
                    "Changes a layer of the skin, such as freckles. `off` takes it away.",
                ),
                edit(
                    "character base <skin>",
                    "changed the character",
                    "Picks a finished skin, or `plain`.",
                ),
                edit(
                    "character <what:undo|redo|new>",
                    "changed the character",
                    "Takes back the last change, makes it again, or starts a new character.",
                ),
                edit(
                    "character gender <gender:female|male>",
                    "changed the character",
                    "Shows the woman or the man.",
                ),
                writes(
                    "character save <id> [<name...>]",
                    "saved the character",
                    "Writes the character to a file of the open mod.",
                ),
                edit(
                    "character load <character...>",
                    "changed the character",
                    "Reads a character of the open mod by its id, or a file.",
                ),
                reads(
                    "character <what:list|looks|times|clothes>",
                    "Lists the saved characters, the styles, how long the last changes took, or the clothes.",
                ),
                view(
                    "character clothes check",
                    "Measures whether the body shows through the clothes.",
                ),
                writes(
                    "character bake <id> [<names...>]",
                    "baked the character",
                    "Writes the models and textures of the character into the open mod.",
                ),
                view(
                    "character viseme <shape>",
                    "Holds the mouth in a shape from 0 to 15. `off` lets go of it.",
                ),
                view(
                    "character camera <view:face|eyes|mouth|profile|bust|full>",
                    "Moves the camera to a part of the character.",
                ),
                edit(
                    "character wear <clothes>",
                    "changed the character",
                    "Puts clothes on the character.",
                ),
                edit(
                    "character undress [<clothes>]",
                    "changed the character",
                    "Takes off the clothes or the hat.",
                ),
                edit(
                    "character hat <hat>",
                    "changed the character",
                    "Puts a hat on the character. `none` takes it off.",
                ),
                edit(
                    "character equip <slot> <model>",
                    "changed the character",
                    "Puts a model into a slot. `none` takes it out.",
                ),
                edit(
                    "character tint <clothes> <part> <color...>",
                    "changed the character",
                    "Paints a part of the clothes. `reset` takes the paint away.",
                ),
                edit(
                    "character outfit <outfit>",
                    "changed the character",
                    "Puts on a full outfit. `none` takes it off.",
                ),
                edit(
                    "character outfit random <seed:i>",
                    "changed the character",
                    "Puts on a random outfit.",
                ),
                view(
                    "character soft <how...>",
                    "Changes how the soft parts of the body move.",
                ),
                view(
                    "character cloth <how...>",
                    "Turns the loose cloth `on` or `off`, or takes `live`, `freeze`, `reset`, `step`, `guide` or `status`.",
                ),
                view(
                    "character panel <panel:face|body|skin|hair|style|clothes|expression>",
                    "Opens a part of the creator window.",
                ),
            ],
        )
    },
];

/// What a place in a usage takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Takes {
    Text,
    Number,
    Whole,
    OneOf(Vec<&'static str>),
}

/// One part of a usage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Word(&'static str),
    Value(&'static str, Takes),
    Rest(&'static str),
    Maybe(Vec<Part>),
}

/// The parts of a usage of the table. It panics when the usage is not
/// written as the rules at the top of this file say, which a test finds.
pub fn parts(usage: &'static str) -> Vec<Part> {
    let mut rest = usage;
    let found = parts_until(&mut rest, false);
    assert!(rest.is_empty(), "a bracket too many in {usage:?}");
    found
}

fn parts_until(rest: &mut &'static str, inside: bool) -> Vec<Part> {
    let mut parts = Vec::new();
    loop {
        *rest = rest.trim_start();
        let Some(first) = rest.chars().next() else {
            assert!(!inside, "a bracket stays open");
            return parts;
        };
        match first {
            ']' => {
                assert!(inside, "a bracket closes nothing");
                *rest = &rest[1..];
                return parts;
            }
            '[' => {
                *rest = &rest[1..];
                parts.push(Part::Maybe(parts_until(rest, true)));
            }
            '<' => {
                let (value, after) = rest[1..].split_once('>').expect("a value stays open");
                *rest = after;
                parts.push(value_part(value));
            }
            _ => {
                let end = rest.find([' ', ']']).unwrap_or(rest.len());
                parts.push(Part::Word(&rest[..end]));
                *rest = &rest[end..];
            }
        }
    }
}

fn value_part(text: &'static str) -> Part {
    if let Some(name) = text.strip_suffix("...") {
        return Part::Rest(name);
    }
    let Some((name, takes)) = text.split_once(':') else {
        return Part::Value(text, Takes::Text);
    };
    Part::Value(
        name,
        match takes {
            "n" => Takes::Number,
            "i" => Takes::Whole,
            words => Takes::OneOf(words.split('|').collect()),
        },
    )
}

impl Takes {
    fn fits(&self, word: &str) -> bool {
        match self {
            Takes::Text => true,
            Takes::Number => word.parse::<f64>().is_ok_and(f64::is_finite),
            Takes::Whole => word.parse::<u32>().is_ok(),
            Takes::OneOf(words) => words.contains(&word),
        }
    }
}

/// The values of a line, by the names that the usage has for them.
pub type Values = Vec<(&'static str, String)>;

fn fit(parts: &[Part], words: &[&str]) -> Option<Values> {
    let Some((part, later)) = parts.split_first() else {
        return words.is_empty().then(Vec::new);
    };
    let with = |name, taken: &[&str], left: &[&str]| {
        let mut values = vec![(name, taken.join(" "))];
        values.extend(fit(later, left)?);
        Some(values)
    };
    match part {
        Part::Word(word) => (words.first() == Some(word)).then(|| fit(later, &words[1..]))?,
        Part::Value(name, takes) => {
            let word = words.first().filter(|word| takes.fits(word))?;
            with(name, &[word], &words[1..])
        }
        Part::Rest(name) => {
            (1..=words.len()).find_map(|end| with(name, &words[..end], &words[end..]))
        }
        Part::Maybe(inner) => {
            let joined: Vec<Part> = inner.iter().chain(later).cloned().collect();
            fit(&joined, words).or_else(|| fit(later, words))
        }
    }
}

impl Row {
    /// The values of a line when it is this command.
    pub fn fit(&self, words: &[&str]) -> Option<Values> {
        fit(&parts(self.usage), words)
    }

    /// The usage as people read it: `<x>` for a number and `on|off` for a
    /// choice.
    pub fn shown(&self) -> String {
        shown(&parts(self.usage))
    }
}

fn shown(parts: &[Part]) -> String {
    parts
        .iter()
        .map(|part| match part {
            Part::Word(word) => (*word).to_owned(),
            Part::Value(_, Takes::OneOf(words)) => words.join("|"),
            Part::Value(name, _) => format!("<{name}>"),
            Part::Rest(name) => format!("<{name}...>"),
            Part::Maybe(inner) => format!("[{}]", shown(inner)),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every row that Studio knows, or that the character preview knows.
pub fn rows(character: bool) -> impl Iterator<Item = &'static Row> {
    GROUPS
        .iter()
        .filter(move |group| character || !group.character)
        .flat_map(|group| group.rows)
}

/// The commands that only the player runs. Studio refuses them from an AI in
/// every mode.
pub fn for_the_player() -> impl Iterator<Item = &'static Row> {
    rows(false).filter(|row| row.effect == Effect::Player)
}

/// A line that is a command of the table.
#[derive(Clone, Debug)]
pub struct Known {
    /// The first row that the line fits. It names the change.
    pub row: &'static Row,
    pub values: Values,
    /// The strictest effect of all rows that the line fits.
    pub effect: Effect,
}

/// The command that `words` are, or nothing when the table has none.
pub fn find(words: &[&str], character: bool) -> Option<Known> {
    let mut found: Option<Known> = None;
    for row in rows(character) {
        let Some(values) = row.fit(words) else {
            continue;
        };
        match &mut found {
            Some(known) => known.effect = known.effect.max(row.effect),
            None => {
                found = Some(Known {
                    row,
                    values,
                    effect: row.effect,
                });
            }
        }
    }
    found
}

/// The ways to write the commands that begin like `words`, for the answer to
/// words that fit none. There are at most 6 of them.
pub fn near(words: &[&str], character: bool) -> Vec<String> {
    let alike = |row: &Row| {
        parts(row.usage)
            .iter()
            .zip(words)
            .take_while(|(part, word)| matches!(part, Part::Word(own) if own == *word))
            .count()
    };
    let best = rows(character).map(alike).max().unwrap_or(0);
    if best == 0 {
        return Vec::new();
    }
    rows(character)
        .filter(|row| alike(row) == best && row.effect != Effect::Player)
        .take(6)
        .map(Row::shown)
        .collect()
}

/// The command reference of `docs/modding-sdk/studio/AGENT.md`.
pub fn reference() -> String {
    let mut text = String::new();
    for group in GROUPS {
        text.push_str(&format!("### {}\n\n{}\n\n", group.title, group.about));
        for row in group.rows {
            text.push_str(&format!(
                "- `{}` ({}): {}\n",
                row.shown(),
                row.effect.word(),
                row.text
            ));
        }
        text.push('\n');
    }
    text.truncate(text.trim_end().len());
    text.push('\n');
    text
}
