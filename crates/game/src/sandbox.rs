//! Sandbox-specific level preparation and in-game tools.

use crate::lifecycle::{Installer, LevelPreparation, Prepared};
use crate::modules::ResolverSource;
use crate::sim_host::SceneSwap;
use crate::ui_view::{Ui, UiIntents};
use crate::viewer::{self, LoadedScene};
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use session::Request;
use sim::action::{Action, ArenaOrder};
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};
use ui::intent::Intent;
use ui::screens::sandbox_spawn::{AbilityChoice, Npc, WeaponChoice};
use vfs::resolver::Resolver;
use vfs::{Discovery, Game};

/// Quick-start alias used by the console and launcher.
pub const QUICK_START: &str = "sandbox";
/// The default destination.
pub(crate) fn quick_module(game: Game) -> &'static str {
    if game == Game::Kotor2 {
        "101per"
    } else {
        DEFAULT_MODULE
    }
}
pub(crate) const DEFAULT_MODULE: &str = "sta_m45ad";

/// Where the terminal stands from the player's arrival on the sandbox
/// (metres ahead and to the left of the way the player faces), and how far
/// it turns from facing the way the player faces (degrees).
const TERMINAL_AHEAD: f32 = -2.5;
const TERMINAL_LEFT: f32 = 3.0;

/// Where the Sandbox terminal stands and the way it faces, for an
/// arrival at `at` facing `yaw` (`Stage::with_sandbox_stations`).
pub(crate) fn terminal(at: [f32; 3], yaw: f32, tsl: bool) -> ([f32; 3], f32) {
    // Rotate the TSL pair into the forward field of view, leaving the
    // centre clear and keeping K1's original placement.
    let yaw = if tsl { yaw - 100.0 } else { yaw };
    let (sin, cos) = sim::math::sin_cos_deg(yaw);
    let [x, y, z] = at;
    let place = [
        x + cos * TERMINAL_AHEAD - sin * TERMINAL_LEFT,
        y + sin * TERMINAL_AHEAD + cos * TERMINAL_LEFT,
        z,
    ];
    (place, yaw)
}

/// Resolve the two virtual props against the mechanics game's native art.
pub(crate) fn props(tsl: bool) -> BTreeMap<&'static str, (&'static str, &'static str)> {
    use crate::stage::{
        BENCH_SOURCE_MODULE, BENCH_SOURCE_TEMPLATE, SANDBOX_BENCH_TEMPLATE,
        SANDBOX_TERMINAL_TEMPLATE, TSL_BENCH_MODULE, TSL_BENCH_TEMPLATE,
    };
    let bench = if tsl {
        (TSL_BENCH_TEMPLATE, TSL_BENCH_MODULE)
    } else {
        (BENCH_SOURCE_TEMPLATE, BENCH_SOURCE_MODULE)
    };
    BTreeMap::from([
        (
            SANDBOX_TERMINAL_TEMPLATE,
            (sim::arena::TERMINAL_TEMPLATE, crate::made::BASE_ARCHIVES),
        ),
        (SANDBOX_BENCH_TEMPLATE, bench),
    ])
}

/// The local reticle and the authority use the same equipped hands.
pub(crate) fn holding_tool(snapshot: &sim::Snapshot, actor: sim::SimId) -> bool {
    sim::inventory::slots::SETS[0]
        .into_iter()
        .any(|slot| snapshot.worn(actor.0, slot) == Some(sim::inventory::TOOL_BLASTER))
}

pub(crate) fn pistol_template(tsl: bool) -> &'static str {
    if tsl {
        "w_blaste_01"
    } else {
        "g_w_blstrpstl001"
    }
}

/// Install the tool's inventory art only for the lifetime of its session.
pub(crate) fn tool_display(assets: &mut ui::assets::GuiAssets, game: Option<Game>) {
    let display = game.and_then(|game| {
        let mut look = assets.item(pistol_template(game == Game::Kotor2))?;
        look.name = ui::strings::sandbox::TOOL.to_vec();
        look.tag = sim::inventory::TOOL_BLASTER.into();
        look.requirements.clear();
        look.stats = vec![ui::assets::Stat {
            upgrade: None,
            line: ui::strings::sandbox::TOOL_DAMAGE.to_vec(),
        }];
        look.critical = None;
        look.edges.clear();
        look.upgrade = None;
        look.upgrades = 0;
        look.description = ui::strings::sandbox::TOOL_DESCRIPTION.to_vec();
        Some(look)
    });
    assets.set_item_override(sim::inventory::TOOL_BLASTER, display);
}

/// Registers the zero-damage tool when a native pistol model is available.
fn with_tool(library: sim::script::Library, tsl: bool) -> sim::script::Library {
    let catalog = library.items();
    let pistol = pistol_template(tsl);
    if let Some(pistol) = catalog.get(pistol) {
        let mut tool = pistol.clone();
        tool.template = sim::inventory::TOOL_BLASTER.into();
        tool.tag = tool.template.clone();
        tool.cased_tag = tool.template.clone();
        tool.name = u32::MAX;
        tool.needs.clear();
        tool.limits.clear();
        tool.droids = None;
        tool.upgrades.clear();
        tool.slot_kinds.clear();
        tool.parts.clear();
        tool.upgrade_level = 0;
        for weapon in [&mut tool.weapon, &mut tool.bare].into_iter().flatten() {
            weapon.dice = 0;
            weapon.bonus_dice = 0;
            weapon.damage_bonus = 0;
            weapon.proficiency = None;
            weapon.specialization = None;
        }
        let items = sim::inventory::Catalog::new(catalog.iter().cloned().chain([tool]));
        return library.with_items(items);
    }
    bevy::log::warn!("Sandbox Tool Blaster source {pistol} is unavailable");
    library
}

pub(crate) type Creatures = Arc<BTreeMap<String, Arc<sim::module::ObjectData>>>;

pub(crate) struct Preparation {
    discovery: Discovery,
    profile: Option<crate::profile::LoadedProfile>,
    other: OnceLock<Installer>,
    rules: OnceLock<sim::Level>,
}

impl Preparation {
    pub(crate) fn new(
        discovery: &Discovery,
        profile: Option<&crate::profile::LoadedProfile>,
    ) -> Self {
        Self {
            discovery: Discovery {
                installs: discovery.installs.clone(),
                refusals: Vec::new(),
            },
            profile: profile.cloned(),
            other: OnceLock::new(),
            rules: OnceLock::new(),
        }
    }

    fn foreign(&self, installer: &Installer, game: Game) -> Result<&Installer, String> {
        if let Some(other) = self.other.get() {
            return Ok(other);
        }
        let other = installer.inherit_policy(Installer::open_with_profile(
            &self.discovery,
            game,
            Arc::clone(&installer.anims),
            true,
            self.profile.as_ref(),
        )?);
        let _ = self.other.set(other);
        self.other
            .get()
            .ok_or_else(|| "The game files for this Sandbox area are not available.".into())
    }

    /// Reuse a uniquely owned script library. The complete native library,
    /// including its tool and roster, is shared by all foreign destinations.
    fn populate(&self, installer: &Installer, level: sim::Level) -> Result<sim::Level, String> {
        let scripts = level
            .scripts()
            .cloned()
            .ok_or("The Sandbox rules library is missing.")?;
        let level = level.without_scripts();
        let library =
            Arc::unwrap_or_clone(scripts).with_shared_creatures(self.creatures(installer));
        Ok(level.with_scripts(with_tool(library, installer.game == Game::Kotor2)))
    }

    fn rules_on(&self, installer: &Installer, level: sim::Level) -> Result<sim::Level, String> {
        if self.rules.get().is_none() {
            let module = if installer.game == Game::Kotor2 {
                crate::stage::TSL_RULES_MODULE
            } else {
                crate::arena::BASE_MODULE
            };
            let ask = installer.request(module, None, 1);
            let prepared = installer.prepare_map(&ask, false, None, &|_| {})?;
            let _ = self
                .rules
                .set(self.populate(installer, prepared.plan.level)?);
        }
        let rules = self
            .rules
            .get()
            .ok_or("The Sandbox rules are not available.")?;
        let native = rules.module().ok_or("Sandbox mode has no area data.")?;
        let mut map = level
            .module()
            .ok_or("This Sandbox area has no data.")?
            .as_ref()
            .clone();
        let library = rules
            .scripts()
            .ok_or("Sandbox mode has no rules library.")?
            .clone();
        map.game = installer.key().into();
        map.repute = native.repute.clone();
        map.force_costs = native.force_costs.clone();
        map.force_items = native.force_items.clone();
        map.globals = native.globals.clone();
        map.traps = native.traps.clone();
        map.bags = native.bags.clone();
        map.ranges = native.ranges;
        map.encounter_tables = native.encounter_tables.clone();
        map.force = native.force.clone();
        map.force.rooms.clear();
        Ok(level
            .with_module(map)
            .with_scripts(library)
            .with_mods(installer.install().mods()?))
    }

    fn creatures(&self, installer: &Installer) -> Creatures {
        Arc::clone(installer.install().sandbox_creatures.get_or_init(|| {
            let mut shared = match installer.base_resolver() {
                Ok(resolver) => session::sandbox_creatures(
                    &ResolverSource(resolver),
                    None,
                    |name| warn!(%name, "Sandbox base creature template could not be parsed"),
                ),
                Err(error) => {
                    warn!(%error, "Sandbox base creature catalogue unavailable");
                    BTreeMap::new()
                }
            };
            let modules = Resolver::modules_of_install(installer.index());
            let by_module = viewer::par_map(&modules, |module| match installer.resolver(module) {
                Ok(resolver) => session::sandbox_creatures(
                    &ResolverSource(&resolver),
                    Some(module),
                    |name| warn!(%name, %module, "Sandbox creature template could not be parsed"),
                ),
                Err(error) => {
                    warn!(%module, %error, "Sandbox creature catalogue module unavailable");
                    BTreeMap::new()
                }
            });
            shared.extend(by_module.into_iter().flatten());
            Arc::new(shared)
        }))
    }
}

impl LevelPreparation for Preparation {
    fn prepare(
        &self,
        installer: &Installer,
        request: &Request,
        scene: bool,
        warm_scene: Option<(LoadedScene, f64)>,
        progress: &dyn Fn(f32),
    ) -> Result<Prepared, String> {
        let destination =
            ui::sandbox::destination_for_module(&request.module, request.arrival.as_deref())
                .ok_or("That area is not available in Sandbox.")?;
        let foreign = destination.game != installer.game;
        let source = if foreign {
            self.foreign(installer, destination.game)?
        } else {
            installer
        };
        let mut map_request = request.clone();
        map_request.game = source.key().into();
        map_request.arrival = destination.arrival.map(str::to_string);
        let mut prepared = source.prepare_map(&map_request, scene, warm_scene, progress)?;
        let level = if foreign {
            self.rules_on(installer, prepared.plan.level)?
        } else {
            self.populate(installer, prepared.plan.level)?
        };
        prepared.plan.level = crate::stage::Stage::sandbox_level(
            installer,
            level,
            map_request.arrival.as_deref(),
            request.seats,
        )?;
        prepared.plan.request.game = installer.key().into();
        Ok(prepared)
    }
}

pub(crate) struct SandboxPlugin;
impl Plugin for SandboxPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                spawn_catalogue.before(crate::ui_view::Stepped),
                spawn_order.after(crate::ui_view::Stepped),
            ),
        );
    }
}

#[derive(Default)]
struct Catalogue {
    npcs: Vec<Npc>,
    feats: Vec<AbilityChoice>,
    powers: Vec<AbilityChoice>,
    weapons: Vec<WeaponChoice>,
}

#[derive(Default)]
struct CatalogueWork {
    mixed: bool,
    identity: Option<std::sync::Weak<sim::script::Library>>,
    task: Option<Task<Catalogue>>,
}

fn spawn_catalogue(
    rules: Option<Res<crate::profile::ActiveRules>>,
    swap: Option<Res<SceneSwap>>,
    session: Option<Res<crate::save_view::SandboxSession>>,
    mut ui: ResMut<Ui>,
    mut work: Local<CatalogueWork>,
) {
    let Some(library) = session.and_then(|_| swap.as_ref().and_then(|swap| swap.level.scripts()))
    else {
        if work.identity.take().is_some() {
            work.task = None;
            ui.vm.sandbox.npcs.clear();
            ui.vm.sandbox.feats.clear();
            ui.vm.sandbox.powers.clear();
            ui.vm.sandbox.weapons.clear();
            ui.vm.sandbox.catalogue_loading = false;
        }
        return;
    };
    let mixed = rules
        .as_ref()
        .map_or(&rules::DEFAULTS, |rules| &*rules.0)
        .weapons
        .pistol
        .allow_saber_blaster;
    let identity = Arc::downgrade(library);
    if work.mixed != mixed
        || !work
            .identity
            .as_ref()
            .is_some_and(|last| last.ptr_eq(&identity))
    {
        let Some(assets) = ui.assets.as_ref() else {
            return;
        };
        let (game, index, base) = assets.lookup_source();
        let library = Arc::clone(library);
        work.task = Some(AsyncComputeTaskPool::get().spawn(async move {
            let mut assets = ui::assets::GuiAssets::with(game, index, base);
            build_catalogue(&library, &mut assets, mixed)
        }));
        work.mixed = mixed;
        work.identity = Some(identity);
        ui.vm.sandbox.catalogue_loading = true;
    }
    let Some(task) = work.task.as_mut() else {
        return;
    };
    let Some(catalogue) = block_on(poll_once(task)) else {
        return;
    };
    work.task = None;
    ui.vm.sandbox.catalogue_revision = ui.vm.sandbox.catalogue_revision.wrapping_add(1);
    ui.vm.sandbox.npcs = catalogue.npcs;
    ui.vm.sandbox.feats = catalogue.feats;
    ui.vm.sandbox.powers = catalogue.powers;
    ui.vm.sandbox.weapons = catalogue.weapons;
    ui.vm.sandbox.catalogue_loading = false;
}

fn build_catalogue(
    library: &sim::script::Library,
    assets: &mut ui::assets::GuiAssets,
    mixed: bool,
) -> Catalogue {
    let npcs = npc_choices(library, assets);
    let (feats, powers) = ability_choices(library, assets);
    let weapons = weapon_choices(library, assets, mixed);
    Catalogue {
        npcs,
        feats,
        powers,
        weapons,
    }
}
fn npc_choices(library: &sim::script::Library, assets: &mut ui::assets::GuiAssets) -> Vec<Npc> {
    use sim::inventory::slots::{BODY, LEFT_WEAPON, RIGHT_WEAPON};
    // Look up solid counterparts by model so modded row numbers work too.
    let appearances = assets.table("appearance");
    let bodies: BTreeMap<_, _> = appearances
        .iter()
        .flat_map(|table| {
            (0..table.cells.len()).filter_map(|row| {
                let model = table.text(row, "race")?.to_ascii_lowercase();
                Some((model, u16::try_from(row).ok()?))
            })
        })
        .collect();
    let mut entries = Vec::new();
    let mut variants = BTreeMap::new();
    for (template, facts) in library.creatures() {
        let Some(sheet) = facts.sheet else { continue };
        let name = if facts.name.trim().is_empty() {
            fmt_odyssey::resref_of(template)
        } else {
            facts.name.trim()
        };
        // Template/tag conventions affect only the optional weapon suffix.
        // Never classify a creature by words in its translated display name.
        let identity = format!("{} {}", fmt_odyssey::resref_of(template), facts.tag);
        let generic = include_str!("../../../data/ui/sandbox_generic.txt")
            .split_whitespace()
            .any(|word| identity.contains(word));
        let mut weapons = Vec::new();
        for item in facts
            .inventory
            .iter()
            .filter(|item| matches!(item.slot, Some(LEFT_WEAPON | RIGHT_WEAPON)))
        {
            let weapon = assets
                .item(&item.template)
                .map(|art| String::from_utf8_lossy(&art.name).into_owned())
                .unwrap_or_else(|| fmt_odyssey::resref_of(&item.template).to_string());
            if !weapon.ends_with(": Null") && !weapons.contains(&weapon) {
                weapons.push(weapon);
            }
        }
        let armour = facts
            .inventory
            .iter()
            .find(|item| item.slot == Some(BODY))
            .map(|item| item.template.clone());
        let mut loadout = sheet
            .weapons
            .iter()
            .flatten()
            .map(|weapon| weapon.base_item)
            .collect::<Vec<_>>();
        loadout.sort_unstable();
        // The sheet describes equipped combat properties independently of
        // the template resrefs that supply the model and texture.
        // Drops and module-local item resrefs do not determine a combat variant.
        // Compare actual combat values within a name, including non-hashable
        // strike data. The representative template identifies the variant.
        let stats = (
            sheet,
            &facts.classes,
            facts.hit_points,
            facts.multiplier_set,
            facts.strike,
        );
        let choices = variants.entry(name.to_lowercase()).or_insert_with(Vec::new);
        let index = choices
            .iter()
            .position(|(known, _)| *known == stats)
            .unwrap_or_else(|| {
                choices.push((stats, template.clone()));
                choices.len() - 1
            });
        entries.push(Npc {
            loadout: loadout
                .iter()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join("/"),
            combat_key: choices[index].1.clone(),
            level: sheet.level,
            health: sheet.max_hp,
            force: sheet.force_points(),
            feats: sheet.feats.rows().collect(),
            template: template.clone(),
            name: name.into(),
            weapons: if !generic && !facts.name.is_empty() {
                String::new()
            } else {
                weapons.join(" / ")
            },
            preview_body: facts.body.and_then(|body| {
                let model = appearances
                    .as_ref()?
                    .text(usize::from(body.appearance), "race")?
                    .to_ascii_lowercase();
                let name = model.strip_prefix("c_holo")?;
                ["n_", "c_"]
                    .iter()
                    .find_map(|prefix| bodies.get(&format!("{prefix}{name}")).copied())
            }),
            portrait: facts.body.map(|body| ui::vm::SceneView::Dressed {
                appearance: body.appearance,
                armour,
                good_evil: Some(sheet.good_evil),
            }),
        });
    }
    entries.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.template.cmp(&b.template))
    });
    entries
}
fn ability_choices(
    library: &sim::script::Library,
    assets: &mut ui::assets::GuiAssets,
) -> (Vec<AbilityChoice>, Vec<AbilityChoice>) {
    let mut choices = |table, max, icon| {
        let mut choices: Vec<_> = (0..assets.rows(table).min(usize::from(max)))
            .filter_map(|row| {
                let name = assets.cell_text(table, row, "name")?;
                (!name.is_empty()).then(|| ui::screens::sandbox_spawn::AbilityChoice {
                    row: row as u16,
                    name: String::from_utf8_lossy(&name).into_owned(),
                    icon: assets.cell(table, row, icon),
                })
            })
            .collect();
        choices.sort_by_cached_key(|choice| choice.name.to_lowercase());
        choices
    };
    let feats = choices("feat", sim::combat::sheet::Feats::ROWS, "icon");
    let mut powers = choices("spells", sim::combat::sheet::Powers::ROWS, "iconresref");
    powers.retain(|choice| {
        let power = library.spell(choice.row);
        power.shown && power.menu != sim::script::Menu::None
    });
    (feats, powers)
}
fn weapon_choices(
    library: &sim::script::Library,
    assets: &mut ui::assets::GuiAssets,
    mixed: bool,
) -> Vec<WeaponChoice> {
    use sim::inventory::slots::{LEFT_WEAPON, RIGHT_WEAPON};
    // A single representative per one-handed delivery type lets the UI
    // use the inventory rules without knowing about simulation weapons.
    let mut groups = Vec::<sim::combat::sheet::Weapon>::new();
    let mut weapons: Vec<_> = library
        .items()
        .iter()
        .filter(|item| {
            item.weapon.is_some()
                && item.slots & (1 << RIGHT_WEAPON) != 0
                && item.template != sim::inventory::TOOL_BLASTER
        })
        .filter_map(|item| {
            let look = assets.item(&item.template)?;
            let weapon = item.weapon?;
            let pairs = sim::inventory::pairs_with(&weapon, &weapon, mixed);
            let dual = pairs.then(|| {
                groups
                    .iter()
                    .position(|other| {
                        std::mem::discriminant(&other.delivery)
                            == std::mem::discriminant(&weapon.delivery)
                    })
                    .unwrap_or_else(|| {
                        groups.push(weapon);
                        groups.len() - 1
                    })
            });
            let off = pairs && item.slots & (1 << LEFT_WEAPON) != 0;
            let catalog = library.items();
            let colours = matches!(weapon.delivery, sim::combat::Delivery::Saber(_))
                .then(|| {
                    let mut colours: Vec<_> = catalog
                        .iter()
                        .filter_map(|crystal| {
                            let template = catalog.recolour(crystal, item)?;
                            let colour = crystal_colour(&crystal.template)
                                .unwrap_or_else(|| fmt_odyssey::resref_of(&crystal.template));
                            Some((template.to_string(), colour.to_string()))
                        })
                        .collect();
                    colours.sort_by(|a, b| a.1.cmp(&b.1));
                    colours.dedup_by(|a, b| a.1.eq_ignore_ascii_case(&b.1));
                    colours
                })
                .unwrap_or_else(Vec::new);
            Some(ui::screens::sandbox_spawn::WeaponChoice {
                template: item.template.clone(),
                name: String::from_utf8_lossy(&look.name)
                    .trim_end_matches(": Null")
                    .to_string(),
                icon: look.icon,
                dual,
                partners: Vec::new(),
                off,
                colours,
            })
        })
        .collect();
    for choice in &mut weapons {
        if let Some(main) = choice.dual {
            choice.partners = groups
                .iter()
                .enumerate()
                .filter_map(|(index, left)| {
                    sim::inventory::pairs_with(&groups[main], left, mixed).then_some(index)
                })
                .collect();
        }
    }
    weapons.retain(|weapon| {
        !weapon.name.trim().is_empty()
            && !weapon.template.to_ascii_lowercase().starts_with("g_w_null")
            && !weapon.name.eq_ignore_ascii_case("null")
    });
    weapons.sort_by_cached_key(|weapon| weapon.name.to_lowercase());
    weapons.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
    weapons
}
pub(crate) fn tool_label(operation: &sim::sandbox::Operation) -> &'static str {
    use sim::sandbox::Operation;
    match operation {
        Operation::Spawn(_) => ui::strings::sandbox::TOOL_SPAWN,
        Operation::Customize(_) => ui::strings::sandbox::TOOL_CUSTOMIZE,
        Operation::Delete => ui::strings::sandbox::DELETE_NPC,
    }
}

fn spawn_order(
    mut flight: Option<ResMut<crate::pad::Noclip>>,
    mut ui: ResMut<Ui>,
    session: Option<Res<crate::save_view::SandboxSession>>,
    mut intents: ResMut<UiIntents>,
    outgoing: Option<ResMut<crate::loot::Outgoing>>,
) {
    let mut outgoing = outgoing;
    let sandbox = session.is_some();
    let allowed = sandbox && ui.stack.live_overlay();
    intents.0.retain(|intent| {
        if matches!(intent, Intent::SandboxToggleFlight) {
            if allowed && let Some(flight) = flight.as_mut() {
                flight.toggle = true;
            }
            return false;
        }
        if matches!(intent, Intent::SandboxToggleGod) {
            if sandbox && let Some(outgoing) = outgoing.as_mut() {
                outgoing.0.push(Action::Arena(ArenaOrder::God));
            }
            return false;
        }
        let order = match intent {
            Intent::SandboxSpawn {
                template,
                appearance,
                copy_to_tool,
                hostile,
                ai,
                target_player,
            } => {
                let spawn = sim::sandbox::Spawn {
                    template: template.clone(),
                    appearance: appearance.clone(),
                };
                if *copy_to_tool {
                    ArenaOrder::SandboxTool(sim::sandbox::ToolSelection {
                        operation: sim::sandbox::Operation::Spawn(spawn),
                        hostile: *hostile,
                        settings: sim::sandbox::NpcSettings {
                            ai: *ai,
                            target_player: *target_player,
                        },
                    })
                } else {
                    ArenaOrder::SandboxSpawn {
                        spawn,
                        hostile: *hostile,
                        ai: *ai,
                        target_player: *target_player,
                    }
                }
            }
            Intent::SandboxCustomize(edit) => {
                let weapons = if edit.dual {
                    sim::sandbox::Weapons::Dual {
                        main: edit.main.clone(),
                        off: edit.off.clone(),
                    }
                } else if let Some(main) = &edit.main {
                    sim::sandbox::Weapons::Single(main.clone())
                } else {
                    sim::sandbox::Weapons::Default
                };
                ArenaOrder::SandboxTool(sim::sandbox::ToolSelection {
                    operation: sim::sandbox::Operation::Customize(sim::sandbox::Customization {
                        hp: edit.hp,
                        fp: edit.fp,
                        feats: edit.feats.clone(),
                        powers: edit.powers.clone(),
                        weapons,
                        hostility: match edit.hostility {
                            ui::sandbox::Hostility::Keep => sim::sandbox::Hostility::Keep,
                            ui::sandbox::Hostility::Friendly => sim::sandbox::Hostility::Friendly,
                            ui::sandbox::Hostility::Hostile => sim::sandbox::Hostility::Hostile,
                        },
                    }),
                    hostile: false,
                    settings: sim::sandbox::NpcSettings {
                        ai: true,
                        target_player: true,
                    },
                })
            }
            Intent::SandboxDelete => ArenaOrder::SandboxTool(sim::sandbox::ToolSelection {
                operation: sim::sandbox::Operation::Delete,
                hostile: false,
                settings: sim::sandbox::NpcSettings {
                    ai: true,
                    target_player: true,
                },
            }),
            Intent::SandboxClearNpcs => ArenaOrder::SandboxClearNpcs,
            Intent::SandboxNpcSettings { ai, target_player } => ArenaOrder::SandboxNpcSettings {
                ai: *ai,
                target_player: *target_player,
            },
            _ => return true,
        };
        if allowed && let ArenaOrder::SandboxNpcSettings { ai, target_player } = &order {
            ui.vm.sandbox.settings = Some((*ai, *target_player));
        }
        if allowed && let ArenaOrder::SandboxTool(tool) = &order {
            ui.vm.sandbox.tool_mode = Some(tool_label(&tool.operation));
        }
        if allowed && let Some(outgoing) = outgoing.as_mut() {
            outgoing.0.push(Action::Arena(order));
        }
        false
    });
}

/// The stock colour properties keyed by resource identity, independent of TLK text.
fn crystal_colour(template: &str) -> Option<&'static str> {
    Some(match fmt_odyssey::resref_of(template) {
        "g_w_sbrcrstl14" | "u_l_colo_01" => "Blue",
        "g_w_sbrcrstl16" | "u_l_colo_02" => "Green",
        "g_w_sbrcrstl15" | "u_l_colo_03" => "Yellow",
        "g_w_sbrcrstl18" | "u_l_colo_04" => "Red",
        "g_w_sbrcrstl17" | "u_l_colo_05" => "Violet",
        "g1_w_sbrcrstl21" | "u_l_colo_06" => "Cyan",
        "u_l_colo_07" => "Silver",
        "u_l_colo_08" => "Orange",
        "u_l_colo_09" => "Viridian",
        "u_l_colo_10" => "Bronze",
        "g1_w_sbrcrstl20" => "Orange-Red",
        _ => return None,
    })
}

/// Alphabetize the full Sandbox inventory without changing Story order.
pub(crate) fn sort_inventory(character: &mut ui::vm::CharacterView) {
    character
        .owned
        .sort_by_cached_key(|item| item.entry.name.to_ascii_lowercase());
}
