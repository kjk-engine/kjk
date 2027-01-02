// Faction Ledger: three guilds, and a screen that shows them (ui/screens/ledger.toml).
//
// The records in `records/guilds.rec.toml` say which ranks there are and how much fame each one
// needs. The game checks that, so the script only asks for a rank. The names and the numbers here
// are the ones that the screen shows.

// What a member gets from the own guild for a kill and for a trade with a merchant.
const FAME_FOR_KILL = 10;
const FAME_FOR_TRADE = 2;

const GUILDS = [
    #{
        id: "faction-ledger:faction/dock_guild",
        name: "Dock Guild",
        rival: "faction-ledger:faction/smugglers",
        ranks: [["Dock Hand", 0], ["Dock Warden", 50], ["Dock Master", 200]],
    },
    #{
        id: "faction-ledger:faction/smugglers",
        name: "Smugglers",
        rival: "faction-ledger:faction/dock_guild",
        ranks: [["Runner", 0], ["Pilot", 50], ["Boss", 200]],
    },
    #{
        id: "faction-ledger:faction/salvagers",
        name: "Salvagers",
        rival: "",
        ranks: [["Picker", 0], ["Cutter", 50], ["Salvage Captain", 200]],
    },
];

// The name under which the script keeps the guild that a player chose.
fn key_of(who) { "chosen." + who }

fn chosen(who) {
    let number = kv_get(key_of(who));
    if number == () { 0 } else { number }
}

fn say(who, text) { set_screen_value(who, "said", text); }

// All guilds, with the rank and the reputation of the player.
fn send_guilds(who) {
    let rows = [];
    let number = 0;
    for guild in GUILDS {
        let rank = faction_rank(who, guild.id);
        let title = if rank == () { "" } else { guild.ranks[rank][0] };
        let known = faction_reputation(who, guild.id);
        rows.push(#{ key: number, cells: [guild.name, title, known.fame, known.infamy] });
        number += 1;
    }
    send_page(who, #{ table: "guilds", first: 0, total: rows.len(), rows: rows });
}

// The ranks of the guild that the player chose. A mark stands beside the rank of the player.
fn send_ranks(who) {
    let guild = GUILDS[chosen(who)];
    let own = faction_rank(who, guild.id);
    let rows = [];
    for (rank, number) in guild.ranks {
        let mark = if number == own { ">" } else { "" };
        rows.push(#{ key: number, cells: [mark, rank[0], rank[1]] });
    }
    send_page(who, #{ table: "ranks", first: 0, total: rows.len(), rows: rows });
    set_screen_value(who, "guild", guild.name);
}

fn pressed(who, data) {
    let guild = GUILDS[chosen(who)];
    let rank = faction_rank(who, guild.id);
    switch data.control {
        "LB_GUILDS" => {
            kv_set(key_of(who), parse_int(data.key));
            send_ranks(who);
        }
        "BTN_JOIN" => {
            if guild.rival != "" && faction_rank(who, guild.rival) != () {
                say(who, "This guild does not take members of its enemy.");
            } else {
                add_faction_membership(who, guild.id, 0);
            }
        }
        "BTN_LEAVE" => remove_faction_membership(who, guild.id),
        "BTN_RISE" => {
            if rank == () {
                say(who, "You are not a member of this guild.");
            } else if rank + 1 == guild.ranks.len() {
                say(who, "You already have the highest rank.");
            } else {
                set_faction_rank(who, guild.id, rank + 1);
            }
        }
    }
}

// The guilds of this script in which the character is a member get more fame for it.
fn win_fame(who, fame) {
    if who == () { return; }
    for guild in GUILDS {
        if faction_rank(who, guild.id) != () { add_reputation(who, guild.id, fame, 0); }
    }
}

// A player's ledger shows what changed, if it is open.
fn refresh(who) {
    for viewer in list_viewers("ledger") {
        if viewer.who == who {
            send_guilds(who);
            send_ranks(who);
        }
    }
}

fn on_event(ctx) {
    let who = ctx.actors[0];
    switch ctx.topic {
        "screen.page.asked" => if ctx.data.table == "guilds" {
            send_guilds(who);
        } else {
            send_ranks(who);
        },
        "screen.pressed" => pressed(who, ctx.data),
        "screen.closed" => kv_remove(key_of(who)),
        "character.died" => win_fame(ctx.actors[1], FAME_FOR_KILL),
        "barter.completed" => win_fame(who, FAME_FOR_TRADE),
        "change.refused" => if ctx.data.reason == "reputation" {
            say(who, "You need more fame for this rank.");
        },
        "faction.membership.changed" => {
            say(who, if ctx.data.joined == "true" { "Welcome to the guild." } else { "You left the guild." });
            refresh(who);
        }
        "faction.rank.changed" => {
            say(who, "You have a new rank.");
            refresh(who);
        }
        "faction.reputation.changed" => if who != () { refresh(who); },
    }
}
