//! Walking destinations from the KotOR Sandbox catalog. Modules and previews
//! are resolved from the player's installation.

pub struct Destination {
    pub game: vfs::Game,
    pub label: &'static str,
    pub id: &'static str,
    pub module: &'static str,
    pub preview: &'static str,
    pub arrival: Option<&'static str>,
}

const fn destination(
    label: &'static str,
    module: &'static str,
    preview: &'static str,
) -> Destination {
    Destination {
        game: vfs::Game::Kotor1,
        label,
        id: module,
        module,
        preview,
        arrival: None,
    }
}

const fn tsl(label: &'static str, module: &'static str, preview: &'static str) -> Destination {
    Destination {
        game: vfs::Game::Kotor2,
        ..destination(label, module, preview)
    }
}

pub fn destination_by_id(id: &str) -> Option<&'static Destination> {
    MAPS.iter()
        .flat_map(|(_, destinations)| *destinations)
        .find(|entry| entry.id == id)
}

pub fn destination_for_module(module: &str, arrival: Option<&str>) -> Option<&'static Destination> {
    let entries = || MAPS.iter().flat_map(|(_, destinations)| *destinations);
    entries()
        .find(|entry| entry.module == module && entry.arrival == arrival)
        .or_else(|| entries().find(|entry| entry.id == module))
}

pub const MAPS: &[(&str, &[Destination])] = &[
    (
        "Dantooine (KotOR 1)",
        &[
            destination("Courtyard", "danm14aa", "lbl_mapm14aa"),
            destination("Crystal Cave", "danm14ae", "lbl_mapm14ae"),
            destination("Grove", "danm14ac", "lbl_mapm14ac"),
            destination("Jedi Enclave", "danm13", "lbl_mapm13aa"),
            destination("Matale Grounds", "danm14ab", "lbl_mapm14ab"),
            destination("Ruins", "danm15", "lbl_mapm15aa"),
            destination("Sandral Estate", "danm16", "lbl_mapm16aa"),
            destination("Sandral Grounds", "danm14ad", "lbl_mapm14ad"),
        ],
    ),
    (
        "Ebon Hawk (KotOR 1)",
        &[
            destination("Ebon Hawk (ebo_m12aa)", "ebo_m12aa", "lbl_mapm12aa"),
            destination("Ebon Hawk (ebo_m40aa)", "ebo_m40aa", "lbl_mapm12aa"),
            destination("Ebon Hawk (ebo_m40ad)", "ebo_m40ad", "lbl_mapm12aa"),
            destination("Ebon Hawk (ebo_m41aa)", "ebo_m41aa", "lbl_mapm12aa"),
        ],
    ),
    (
        "Endar Spire",
        &[
            destination("Command Module", "end_m01aa", "lbl_mapm01aa"),
            destination("Starboard Section", "end_m01ab", "lbl_mapm01ab"),
        ],
    ),
    (
        "Kashyyyk",
        &[
            destination("Czerka Landing Port", "kas_m22aa", "lbl_mapm22aa"),
            destination("Hall of the Chieftain", "kas_m23ad", "lbl_mapm23ad"),
            destination("Lower Shadowlands", "kas_m25aa", "lbl_mapm25aa"),
            destination("The Great Walkway", "kas_m22ab", "lbl_mapm22ab"),
            destination("Upper Shadowlands", "kas_m24aa", "lbl_mapm24aa"),
            destination("Village of Rwookrrorro", "kas_m23aa", "lbl_mapm23aa"),
            destination("Woorwill's Home", "kas_m23ab", "lbl_mapm23ab"),
            destination("Worrroznor's Home", "kas_m23ac", "lbl_mapm23ac"),
        ],
    ),
    (
        "Korriban (KotOR 1)",
        &[
            destination("Dreshdae", "korr_m33aa", "lbl_mapm33aa"),
            destination("Shyrack Caves", "korr_m34aa", "lbl_mapm34aa"),
            destination("Sith Academy", "korr_m35aa", "lbl_mapm35aa"),
            destination("Sith Academy Entrance", "korr_m33ab", "lbl_mapm33ab"),
            destination("Tomb of Ajunta Pall", "korr_m37aa", "lbl_mapm37aa"),
            destination("Tomb of Marka Ragnos", "korr_m38aa", "lbl_mapm38ab"),
            destination("Tomb of Naga Sadow", "korr_m39aa", "lbl_mapm39aa"),
            destination("Tomb of Tulak Hord", "korr_m38ab", "lbl_mapm38aa"),
            destination("Valley of Dark Lords", "korr_m36aa", "lbl_mapm36aa"),
        ],
    ),
    (
        "Leviathan",
        &[
            destination("Bridge", "lev_m40ad", "lbl_mapm40ad"),
            destination("Command Deck", "lev_m40ab", "lbl_mapm40ab"),
            destination("Hangar", "lev_m40ac", "lbl_mapm40ac"),
            destination("Prison Block", "lev_m40aa", "lbl_mapm40aa"),
        ],
    ),
    (
        "Manaan",
        &[
            destination("Ahto East", "manm26ab", "lbl_mapm26ab"),
            destination("Ahto West", "manm26aa", "lbl_mapm26aa"),
            destination("Docking Bay", "manm26ad", "lbl_mapm26ad"),
            destination("East Central", "manm26ae", "lbl_mapm26ae"),
            destination("Hrakert Rift", "manm28ad", "lbl_mapm28ad"),
            destination("Hrakert Station", "manm28aa", "lbl_mapm28aa"),
            destination("Kolto Control", "manm28ac", "lbl_mapm28ac"),
            destination("Sea Floor", "manm28ab", "lbl_mapm28ab"),
            destination("Sith Base", "manm27aa", "lbl_mapm27aa"),
            destination("West Central", "manm26ac", "lbl_mapm26ac"),
        ],
    ),
    (
        "Star Forge",
        &[
            destination("Command Center", "sta_m45ac", "lbl_mapm45ac"),
            destination("Deck 1", "sta_m45aa", "lbl_mapm45aa"),
            destination("Deck 2", "sta_m45ab", "lbl_mapm45ab"),
            Destination {
                arrival: Some("sta_way_player"),
                ..destination("Viewing Platform", "sta_m45ad", "lbl_mapm45ad")
            },
        ],
    ),
    (
        "Taris",
        &[
            destination("Black Vulkar Base (tar_m10aa)", "tar_m10aa", "lbl_mapm10aa"),
            destination("Black Vulkar Base (tar_m10ab)", "tar_m10ab", "lbl_mapm10ab"),
            destination("Black Vulkar Base (tar_m10ac)", "tar_m10ac", "lbl_mapm10ac"),
            destination("Davik's Estate", "tar_m08aa", "lbl_mapm08aa"),
            destination("Hidden Bek Base (tar_m11aa)", "tar_m11aa", "lbl_mapm11aa"),
            destination("Hidden Bek Base (tar_m11ab)", "tar_m11ab", "lbl_mapm11ab"),
            destination("Hideout", "tar_m02af", "lbl_mapm02af"),
            destination("Javyar's Cantina", "tar_m03ae", "lbl_mapm03ae"),
            destination("Lower City", "tar_m03aa", "lbl_mapm03aa"),
            destination(
                "Lower City Apartments (tar_m03ab)",
                "tar_m03ab",
                "lbl_mapm03ab",
            ),
            destination(
                "Lower City Apartments (tar_m03ad)",
                "tar_m03ad",
                "lbl_mapm03ad",
            ),
            destination("Lower Sewers", "tar_m05aa", "lbl_mapm05aa"),
            destination("North Apartments", "tar_m02ad", "lbl_mapm02ad"),
            destination("Sith Base (tar_m09aa)", "tar_m09aa", "lbl_mapm09aa"),
            destination("Sith Base (tar_m09ab)", "tar_m09ab", "lbl_mapm09ab"),
            destination("South Apartments", "tar_m02aa", "lbl_mapm02aa"),
            destination("Swoop Platform", "tar_m03af", "lbl_mapm03af"),
            destination("Undercity", "tar_m04aa", "lbl_mapm04aa"),
            Destination {
                id: "taris-arena",
                arrival: Some("tar02_wppcarena"),
                ..destination("Taris Arena", "tar_m02ae", "lbl_mapm02ae")
            },
            destination("Upper City Cantina", "tar_m02ae", "lbl_mapm02ae"),
            destination("Upper City North", "tar_m02ab", "lbl_mapm02ab"),
            destination("Upper City South", "tar_m02ac", "lbl_mapm02ac"),
            destination("Upper Sewers", "tar_m05ab", "lbl_mapm05ab"),
        ],
    ),
    (
        "Tatooine",
        &[
            destination("Anchorhead", "tat_m17aa", "lbl_mapm17aa"),
            destination("Cantina", "tat_m17af", "lbl_mapm17af"),
            destination("Czerka Office", "tat_m17ag", "lbl_mapm17ae"),
            destination("Docking Bay", "tat_m17ab", "lbl_mapm17ab"),
            destination("Droid Shop", "tat_m17ac", "lbl_mapm17ac"),
            Destination {
                arrival: Some("tat17aa_tat18aa"),
                ..destination("Dune Sea", "tat_m18aa", "lbl_mapm18aa")
            },
            destination("Eastern Dune Sea", "tat_m18ac", "lbl_mapm18ac"),
            destination("Hunting Lodge", "tat_m17ad", "lbl_mapm17ad"),
            destination("Sand People Enclave", "tat_m20aa", "lbl_mapm20aa"),
            destination("Sand People Territory", "tat_m18ab", "lbl_mapm18ab"),
            destination("Swoop Registration", "tat_m17ae", "lbl_mapm17ae"),
        ],
    ),
    (
        "Unknown World",
        &[
            destination("Central Beach", "unk_m41aa", "lbl_mapm41aa"),
            destination("Elder Settlement", "unk_m42aa", "lbl_mapm42aa"),
            destination("North Beach", "unk_m41ac", "lbl_mapm41ac"),
            destination("Rakatan Settlement", "unk_m43aa", "lbl_mapm43aa"),
            destination("South Beach", "unk_m41ab", "lbl_mapm41ab"),
            destination("Temple Catacombs", "unk_m44ab", "lbl_mapm44ab"),
            destination("Temple Exterior", "unk_m41ad", "lbl_mapm41ad"),
            destination("Temple Main Floor", "unk_m44aa", "lbl_mapm44aa"),
            destination("Temple Summit", "unk_m44ac", "lbl_mapm44ac"),
        ],
    ),
    (
        "Yavin Station",
        &[destination("Yavin Station", "liv_m99aa", "lbl_mapm50aa")],
    ),
    (
        "Coruscant",
        &[
            tsl("Coruscant (952COR)", "952cor", "lbl_map952cor"),
            tsl("Coruscant (954COR)", "954cor", "lbl_map954cor"),
            tsl("Ebon Hawk Interior (950COR)", "950cor", "lbl_map003ebo"),
            tsl("Ebon Hawk Interior (953COR)", "953cor", "lbl_map003ebo"),
        ],
    ),
    (
        "Dantooine (KotOR 2)",
        &[
            tsl("Crystal Cave", "604dan", "lbl_map604dan"),
            tsl("Enclave Courtyard", "605dan", "lbl_map605dan"),
            tsl("Enclave Sublevel", "610dan", "lbl_map610dan"),
            tsl("Khoonda", "602dan", "lbl_map602dan"),
            tsl("Khoonda Plains", "601dan", "lbl_map601dan"),
            tsl("Khoonda Plains (603DAN)", "603dan", "lbl_map601dan"),
            tsl("Rebuilt Jedi Enclave", "650dan", "lbl_map650dan"),
        ],
    ),
    (
        "Dxun",
        &[
            tsl("Jungle", "402dxn", "lbl_map402dxn"),
            tsl("Jungle Landing", "401dxn", "lbl_map401dxn"),
            tsl("Jungle Tomb", "410dxn", "lbl_map410dxn"),
            tsl("Mandalorian Cache (404DXN)", "404dxn", "lbl_map400dxn"),
            tsl("Mandalorian Ruins", "403dxn", "lbl_map403dxn"),
            tsl("Sith Tomb", "411dxn", "lbl_map411dxn"),
        ],
    ),
    (
        "Ebon Hawk (KotOR 2)",
        &[
            tsl("Exterior Hull", "002ebo", "lbl_map002ebo"),
            tsl("Interior (001EBO)", "001ebo", "lbl_map001ebo"),
            tsl("Interior (003EBO)", "003ebo", "lbl_map003ebo"),
            tsl("Interior (004EBO)", "004ebo", "lbl_map003ebo"),
            tsl("Interior (005EBO)", "005ebo", "lbl_map003ebo"),
            tsl("Interior (006EBO)", "006ebo", "lbl_map003ebo"),
            tsl("Interior (007EBO)", "007ebo", "lbl_map003ebo"),
            tsl("Interior (012EBO)", "012ebo", "lbl_map003ebo"),
        ],
    ),
    (
        "Harbinger",
        &[
            tsl("Command Deck", "151har", "lbl_map151har"),
            tsl("Command Deck (154HAR)", "154har", "lbl_map151har"),
            tsl("Crew Quarters", "152har", "lbl_map152har"),
            tsl("Engine Deck", "153har", "lbl_map153har"),
        ],
    ),
    (
        "Korriban (KotOR 2)",
        &[
            tsl("Korriban (712KOR)", "712kor", "load_711kor"),
            tsl("Korriban (713KOR)", "713kor", "load_711kor"),
            tsl("Secret Tomb", "711kor", "lbl_map711kor"),
            tsl("Shyrack Cave", "710kor", "lbl_map710kor"),
            tsl("Sith Academy", "702kor", "lbl_map702kor"),
            tsl("Valley of Dark Lords", "701kor", "lbl_map701kor"),
        ],
    ),
    (
        "Malachor V",
        &[
            tsl("Depths", "902mal", "lbl_map902mal"),
            tsl("Surface", "901mal", "lbl_map901mal"),
            tsl("Trayus Academy", "903mal", "lbl_map903mal"),
            tsl("Trayus Academy (908MAL)", "908mal", "lbl_map903mal"),
            tsl("Trayus Academy (909MAL)", "909mal", "lbl_map903mal"),
            tsl("Trayus Core", "904mal", "lbl_map904mal"),
            tsl("Trayus Core (907MAL)", "907mal", "lbl_map904mal"),
            tsl("Trayus Crescent", "905mal", "lbl_map905mal"),
            tsl("Trayus Proving Grounds", "906mal", "lbl_map906mal"),
        ],
    ),
    (
        "Nar Shaddaa",
        &[
            tsl("Docks", "303nar", "lbl_map303nar"),
            tsl("Entertainment Promenade", "306nar", "lbl_map306nar"),
            tsl(
                "Entertainment Promenade (307NAR)",
                "307nar",
                "lbl_map306nar",
            ),
            tsl("Escape Ship", "352nar", "load_351nar"),
            tsl("Goto's Yacht", "351nar", "lbl_map351nar"),
            tsl("Jekk'Jekk Tarr", "304nar", "lbl_map304nar"),
            tsl("Jekk'Jekk Tarr Tunnels", "305nar", "lbl_map305nar"),
            tsl("Refugee Landing Pad", "301nar", "lbl_map301nar"),
            tsl("Refugee Landing Pad (350NAR)", "350nar", "lbl_map301nar"),
            tsl("Refugee Quad", "302nar", "lbl_map302nar"),
        ],
    ),
    (
        "Onderon",
        &[
            tsl("Iziz Cantina", "503ond", "lbl_map503ond"),
            tsl("Iziz Spaceport", "501ond", "lbl_map501ond"),
            tsl("Merchant Quarter", "502ond", "lbl_map502ond"),
            tsl("Merchant Quarter (511OND)", "511ond", "lbl_map511ond"),
            tsl("Royal Palace", "506ond", "lbl_map506ond"),
            tsl("Sky Ramp", "504ond", "lbl_map504ond"),
            tsl("Western Square", "512ond", "lbl_map512ond"),
        ],
    ),
    (
        "Peragus",
        &[
            tsl("Administration Level", "101per", "lbl_map101per"),
            tsl("Asteroid Exterior", "104per", "lbl_map104per"),
            tsl("Dormitories", "105per", "lbl_map105per"),
            tsl("Fuel Depot", "103per", "lbl_map103per"),
            tsl("Hangar Bay", "106per", "lbl_map106per"),
            tsl("Mining Tunnels", "102per", "lbl_map102per"),
        ],
    ),
    (
        "Ravager",
        &[
            tsl("Bridge", "852nih", "lbl_map852nih"),
            tsl("Command Deck", "851nih", "lbl_map851nih"),
            tsl("Ravager (853NIH)", "853nih", "load_852nih"),
        ],
    ),
    (
        "Telos",
        &[
            tsl("Bumani Exchange Corp.", "208tel", "lbl_map208tel"),
            tsl("Cantina", "207tel", "lbl_map207tel"),
            tsl("Czerka Offices", "209tel", "lbl_map209tel"),
            tsl("Czerka Site", "233tel", "lbl_map233tel"),
            tsl("Dock Module", "201tel", "lbl_map201tel"),
            tsl("Entertainment", "202tel", "lbl_map202tel"),
            tsl("Entertainment Module 081", "222tel", "lbl_map222tel"),
            tsl("HK Manufacturing Plant", "299tel", "lbl_map299tel"),
            tsl("Military Base Sub-Level", "298tel", "lbl_map298tel"),
            tsl("Polar Plateau", "261tel", "lbl_map261tel"),
            tsl("Residential 082 East", "203tel", "lbl_map203tel"),
            tsl("Residential 082 West", "204tel", "lbl_map204tel"),
            tsl("Residential 082 West (205TEL)", "205tel", "lbl_map204tel"),
            tsl("Restoration Zone", "231tel", "lbl_map231tel"),
            tsl("Secret Academy", "262tel", "lbl_map262tel"),
            tsl("Suburban (220TEL)", "220tel", "lbl_map220tel"),
            tsl("Suburban (221TEL)", "221tel", "lbl_map221tel"),
            tsl("Suburban (225TEL)", "225tel", "lbl_map221tel"),
            tsl("Telos Orbital Shuttle", "235tel", "load_231tel"),
            tsl("Underground Base", "232tel", "lbl_map232tel"),
        ],
    ),
];

/// NPC customization picked by the user, translated to simulation orders by the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Customization {
    pub hp: u16,
    pub fp: u16,
    pub feats: Vec<u16>,
    pub powers: Vec<u16>,
    pub main: Option<String>,
    pub off: Option<String>,
    pub dual: bool,
    pub hostility: Hostility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hostility {
    Keep,
    Friendly,
    Hostile,
}

/// Values supplied by the active mechanics game's class tables and character.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Terminal {
    /// Localized class names in the game's code page, keyed by class row.
    pub choices: Vec<(u8, Vec<u8>)>,
    /// Name of the character's original class.
    pub starting: Vec<u8>,
    /// Name of the second class, if chosen.
    pub second: Option<Vec<u8>>,
    /// Total level across all trained classes.
    pub level: u8,
    /// Current alignment and the light-side limit.
    pub alignment: (i32, u8),
}
