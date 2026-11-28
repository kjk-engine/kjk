//! The graphics API the render device is made on: the options' Graphics
//! API (`display.backend`), which is Auto, DirectX 12 or Vulkan. Windows is
//! the only system with two APIs compiled in, so only Windows offers a
//! choice. There, Auto and DirectX 12 ask for DirectX 12 first and Vulkan
//! second, and Vulkan asks for Vulkan first and DirectX 12 second. Linux
//! has Vulkan alone and macOS has Metal alone, so kjk asks for nothing
//! there, and Bevy's own choice is the one API the system has. GL is not
//! compiled in. While `WGPU_BACKEND` is set, kjk asks for nothing on any
//! system. Bevy reads the variable itself, so the variable wins over the
//! setting.
//!
//! The API cannot change once the render device exists. A player's run
//! (`crash::PlayerRun`) on Windows therefore puts the API it asks for on
//! trial, as `display` puts a display on trial. Before the render device
//! is made, the file `TRIAL` beside the settings names the API. The file
//! is removed once frames have run for `display::TRIAL_SECONDS`, or when
//! the run ends well. A start that finds the file knows that the start
//! before it did not get going with that API. It asks for the next API in
//! the order instead, saves that API as the setting, and the main menu
//! says so (`BackendReset`). A software adapter refused by
//! `crash::refuse_software_adapter` ends the run with an error, so the
//! next start tries the next API too. kjk never starts itself again after a
//! failed start, so on a machine where both APIs fail each start fails
//! once, with the other API than the start before, and nothing loops.
//!
//! A run with a window that is not a player's, such as a scripted run,
//! asks for the setting's first API and puts nothing on trial, so a script
//! that fails never changes the player's setting. A headless run asks for
//! nothing, as before. A probe's headless run with `KJK_PLAYER_RUN=1` plays
//! a player's run, trial included.
//!
//! A build with DLSS makes its renderer through a Vulkan instance whatever
//! it asks for, as long as the machine has a Vulkan driver (RELEASE.md,
//! "DLSS"). In such a build the setting only decides on a machine without
//! a Vulkan driver.

use std::path::PathBuf;

use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;
use bevy::render::settings::{Backends, WgpuSettings};

use crate::settings::Settings;
use crate::ui_view::Ui;

/// The setting's key.
pub const SETTING: &str = ui::screens::options::GRAPHICS_API;

/// The variable that chooses the API in the setting's place. Bevy reads it.
const VARIABLE: &str = "WGPU_BACKEND";

/// The file an API on trial is noted in, beside the settings.
const TRIAL: &str = "backend-trial";

/// An API that kjk asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    Dx12,
    Vulkan,
}

impl Api {
    const ALL: [Api; 2] = [Api::Dx12, Api::Vulkan];

    /// The setting's value that names the API.
    pub fn name(self) -> &'static str {
        match self {
            Api::Dx12 => "dx12",
            Api::Vulkan => "vulkan",
        }
    }

    fn named(name: &str) -> Option<Api> {
        Api::ALL.into_iter().find(|api| api.name() == name.trim())
    }

    fn backends(self) -> Backends {
        match self {
            Api::Dx12 => Backends::DX12,
            Api::Vulkan => Backends::VULKAN,
        }
    }

    /// The API's name as the player reads it.
    pub fn label(self) -> &'static str {
        match self {
            Api::Dx12 => "DirectX 12",
            Api::Vulkan => "Vulkan",
        }
    }
}

/// The APIs a start on `os` asks for with the setting `setting`, in order.
/// The API the setting names comes first. With Auto, or a value that names
/// no API, DirectX 12 comes first. The list is empty on any system other
/// than Windows, which has a single API.
fn order(os: &str, setting: &str) -> Vec<Api> {
    if os != "windows" {
        return Vec::new();
    }
    let first = Api::named(setting).unwrap_or(Api::Dx12);
    std::iter::once(first)
        .chain(Api::ALL.into_iter().filter(|api| *api != first))
        .collect()
}

/// The setting's values that `os` offers besides Auto
/// (`ui::vm::GraphicsApiView::offered`).
pub fn offered(os: &str) -> Vec<String> {
    order(os, "")
        .into_iter()
        .map(|api| api.name().to_string())
        .collect()
}

/// What a start asks for (none: Bevy's own choice), and the API the start
/// before did not get going with, when that changed what this start asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Asked {
    api: Option<Api>,
    failed: Option<Api>,
}

/// The API a start on `os` asks for. It asks for nothing while
/// `WGPU_BACKEND` is set (`variable`), and nothing on a system with one
/// API. Otherwise it asks for the first API of the setting's `order`. When
/// the start before left that order's API `unfinished` on trial, it asks
/// for the API after that one, and after the last comes the first.
fn asked(os: &str, variable: bool, setting: &str, unfinished: Option<&str>) -> Asked {
    let order = if variable {
        Vec::new()
    } else {
        order(os, setting)
    };
    let failed = unfinished
        .and_then(Api::named)
        .filter(|api| order.contains(api));
    let api = match failed {
        Some(failed) => order
            .iter()
            .position(|api| *api == failed)
            .map(|at| order[(at + 1) % order.len()]),
        None => order.first().copied(),
    };
    Asked { api, failed }
}

/// The run's API: what it asked for, whether `WGPU_BACKEND` was set, and
/// the trial's file while the API is on trial.
#[derive(Resource, Debug, Clone, PartialEq, Eq)]
pub struct GraphicsApi {
    pub asked: Option<Api>,
    pub by_variable: bool,
    trial: Option<PathBuf>,
}

impl GraphicsApi {
    /// `settings` with the API asked for. With none asked, `settings` keep
    /// Bevy's own choice.
    pub fn apply(&self, settings: &mut WgpuSettings) {
        if let Some(api) = self.asked {
            settings.backends = Some(api.backends());
        }
    }

    /// The run ended well, so the API still on trial did no harm.
    pub fn ended_well(&self) {
        if let Some(file) = &self.trial {
            crate::display::end_trial(file);
        }
    }
}

/// The API the last start did not get going with, and the API this start
/// took in its place. The main menu tells the player (`crash::notice`).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackendReset {
    pub failed: Api,
    pub next: Api,
}

impl BackendReset {
    pub fn notice(&self) -> String {
        format!(
            "kjk failed to start with {} last time, so it started with {}. Change the graphics API in Options.",
            self.failed.label(),
            self.next.label()
        )
    }
}

/// The API of this run, read from the settings and the trial's file before
/// the render device is made (`choose_in`).
pub fn choose(windowed: bool, player: bool) -> (GraphicsApi, Option<BackendReset>) {
    choose_in(
        std::env::consts::OS,
        std::env::var(VARIABLE).is_ok(),
        crate::settings::file(),
        windowed,
        player,
    )
}

/// The API of a run on `os` with the settings' file `settings`. A run with
/// a window (`windowed`) asks for the setting's API (`asked`). A player's
/// run (`player`) reads the trial's file beside the settings first, and
/// then puts the API it asks for on trial. When the file named an API of
/// the order, the run asks for the next one, saves it as the setting and
/// returns what it replaced.
fn choose_in(
    os: &str,
    variable: bool,
    settings: Option<PathBuf>,
    windowed: bool,
    player: bool,
) -> (GraphicsApi, Option<BackendReset>) {
    let mut chosen = GraphicsApi {
        asked: None,
        by_variable: variable,
        trial: None,
    };
    if !windowed && !player {
        return (chosen, None);
    }
    let setting = crate::settings::stored_from(settings.as_deref())
        .remove(SETTING)
        .unwrap_or_else(String::new);
    let trial = settings
        .as_ref()
        .filter(|_| player)
        .map(|file| file.with_file_name(TRIAL));
    let unfinished = trial
        .as_ref()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .map(|text| text.lines().nth(1).unwrap_or("").to_string());
    let asked = asked(os, variable, &setting, unfinished.as_deref());
    chosen.asked = asked.api;
    let reset = asked.failed.zip(asked.api).map(|(failed, next)| {
        Settings::load_from(settings.clone()).apply(SETTING, next.name());
        BackendReset { failed, next }
    });
    if let (Some(file), Some(api)) = (trial, asked.api) {
        crate::display::begin_trial(&file, api.name());
        chosen.trial = Some(file);
    }
    (chosen, reset)
}

/// The API asked for in the log, the trial's end, and the options' row.
/// The run inserts `GraphicsApi` (and `BackendReset`) before adding it.
pub struct RenderBackendPlugin;

impl Plugin for RenderBackendPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, tell)
            .add_systems(Update, show)
            .add_systems(Last, settles);
    }
}

fn tell(api: Res<GraphicsApi>, reset: Option<Res<BackendReset>>) {
    info!(
        target: "display",
        asked = ?api.asked,
        variable = api.by_variable,
        on_trial = api.trial.is_some(),
        "graphics API"
    );
    if let Some(reset) = reset {
        warn!(
            target: "display",
            failed = reset.failed.name(),
            next = reset.next.name(),
            "the last start did not get going with this graphics API; the next one instead"
        );
    }
}

/// An API on trial that has run `display::TRIAL_SECONDS` of frames is good.
fn settles(mut api: ResMut<GraphicsApi>, time: Res<Time<Real>>) {
    if api.trial.is_none() || time.elapsed_secs_f64() < crate::display::TRIAL_SECONDS {
        return;
    }
    if let Some(file) = api.trial.take() {
        crate::display::end_trial(&file);
    }
}

/// The options' Graphics API row, once the render device is made: the
/// values this system offers, the API in use, and whether `WGPU_BACKEND`
/// chose it.
fn show(api: Res<GraphicsApi>, adapter: Option<Res<RenderAdapterInfo>>, ui: Option<ResMut<Ui>>) {
    let (Some(adapter), Some(mut ui)) = (adapter, ui) else {
        return;
    };
    if !ui.vm.graphics_api.in_use.is_empty() {
        return;
    }
    ui.vm.graphics_api = ui::vm::GraphicsApiView {
        offered: offered(std::env::consts::OS),
        in_use: in_use(adapter.backend),
        by_variable: api.by_variable,
    };
}

/// The API a render device was made on, as the player reads it.
fn in_use(backend: wgpu::Backend) -> String {
    match backend {
        wgpu::Backend::Dx12 => Api::Dx12.label().into(),
        wgpu::Backend::Vulkan => Api::Vulkan.label().into(),
        wgpu::Backend::Metal => "Metal".into(),
        wgpu::Backend::Gl => "OpenGL".into(),
        other => format!("{other:?}"),
    }
}

/// The checks of the graphics API, in the probe group "camera sizes"
/// (`display::probes`).
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    vec![
        ("graphics_api_order", api_order()),
        ("graphics_api_trial", api_trial()),
    ]
}

/// What a start asks for. On Windows, an unset setting, Auto, DirectX 12 and
/// a value that names no API ask for DirectX 12, and Vulkan asks for
/// Vulkan. A start after one that left DirectX 12 on trial asks for Vulkan.
/// A start after one that left Vulkan on trial asks for DirectX 12, so the
/// order wraps. A trial's file that names no API changes nothing. While
/// `WGPU_BACKEND` is set, a start asks for nothing, whatever the setting
/// and the trial. Linux and macOS ask for nothing. Windows offers DirectX 12
/// and Vulkan besides Auto, and Linux offers nothing besides Auto.
#[cfg(feature = "probes")]
fn api_order() -> Result<String, String> {
    use Api::{Dx12, Vulkan};
    type Case = (
        (&'static str, bool, &'static str, Option<&'static str>),
        Asked,
    );
    let ask = |api, failed| Asked { api, failed };
    let cases: [Case; 12] = [
        (("windows", false, "", None), ask(Some(Dx12), None)),
        (("windows", false, "auto", None), ask(Some(Dx12), None)),
        (("windows", false, "dx12", None), ask(Some(Dx12), None)),
        (("windows", false, "vulkan", None), ask(Some(Vulkan), None)),
        (("windows", false, "gl", None), ask(Some(Dx12), None)),
        (
            ("windows", false, "auto", Some("dx12")),
            ask(Some(Vulkan), Some(Dx12)),
        ),
        (
            ("windows", false, "vulkan", Some("vulkan")),
            ask(Some(Dx12), Some(Vulkan)),
        ),
        (("windows", false, "auto", Some("")), ask(Some(Dx12), None)),
        (("windows", true, "vulkan", Some("dx12")), ask(None, None)),
        (("windows", true, "", None), ask(None, None)),
        (("linux", false, "dx12", Some("vulkan")), ask(None, None)),
        (("macos", false, "vulkan", None), ask(None, None)),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|((os, variable, setting, unfinished), wanted)| {
            let got = asked(os, *variable, setting, *unfinished);
            (got != *wanted).then(|| {
                format!("{os} variable {variable} {setting:?} after {unfinished:?}: {got:?}, wanted {wanted:?}")
            })
        })
        .collect();
    let offers = (offered("windows"), offered("linux"));
    let wanted = (vec!["dx12".to_string(), "vulkan".to_string()], Vec::new());
    sim::probe::check(
        wrong.is_empty() && offers == wanted,
        if wrong.is_empty() {
            format!(
                "{} starts ask as they should; offered {offers:?}",
                cases.len()
            )
        } else {
            format!("{}; offered {offers:?}", wrong.join("; "))
        },
    )
}

/// A player's starts on Windows, with a settings file of Auto and a key
/// bound, in a folder of its own. The first start asks for DirectX 12 and
/// notes it on trial. The process dies, so the file stays. The next start
/// asks for Vulkan, saves Vulkan as the setting while the key stays bound,
/// says that DirectX 12 failed, and notes Vulkan on trial. Its trial ended
/// by this process leaves no file, and the start after it asks for Vulkan
/// with nothing to say. While `WGPU_BACKEND` is set, a start asks for
/// nothing and leaves another process's trial as it is. A scripted run with
/// a window asks for the setting's API and notes nothing, and a headless
/// run asks for nothing.
#[cfg(feature = "probes")]
fn api_trial() -> Result<String, String> {
    use Api::{Dx12, Vulkan};
    let folder = std::env::temp_dir().join(format!("kjk-graphics-api-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let (path, trial) = (folder.join("settings.json"), folder.join(TRIAL));
    let text = serde_json::json!({ SETTING: "auto", "key.stealth": "KeyO" });
    std::fs::write(&path, text.to_string()).map_err(|error| error.to_string())?;
    let start = |variable: bool, windowed: bool, player: bool| {
        choose_in("windows", variable, Some(path.clone()), windowed, player)
    };
    let noted = || {
        std::fs::read_to_string(&trial)
            .ok()
            .and_then(|text| text.lines().nth(1).map(String::from))
    };
    let (first, first_reset) = start(false, true, true);
    let first_noted = noted();
    let (second, second_reset) = start(false, true, true);
    let read = Settings::load_from(Some(path.clone()));
    let saved = read.value(SETTING).map(String::from);
    let key_kept = read.value("key.stealth") == Some("KeyO");
    let second_noted = noted();
    second.ended_well();
    let ended = !trial.exists();
    let (third, third_reset) = start(false, true, true);
    third.ended_well();
    std::fs::write(&trial, "1\ndx12\n").map_err(|error| error.to_string())?;
    let (by_variable, variable_reset) = start(true, true, true);
    by_variable.ended_well();
    let others_kept = noted().as_deref() == Some("dx12");
    let _ = std::fs::remove_file(&trial);
    let (scripted, _) = start(false, true, false);
    let scripted_noted = trial.exists();
    let (headless, _) = start(false, false, false);
    let _ = std::fs::remove_dir_all(&folder);
    let starts = [
        first.asked,
        second.asked,
        third.asked,
        by_variable.asked,
        scripted.asked,
        headless.asked,
    ];
    let notices = (
        first_reset.map(|reset| reset.notice()),
        second_reset.map(|reset| reset.notice()),
        third_reset.is_none() && variable_reset.is_none(),
    );
    let failed_told = "kjk failed to start with DirectX 12 last time, so it started with Vulkan. Change the graphics API in Options.";
    sim::probe::check(
        starts
            == [
                Some(Dx12),
                Some(Vulkan),
                Some(Vulkan),
                None,
                Some(Vulkan),
                None,
            ]
            && notices == (None, Some(failed_told.to_string()), true)
            && first_noted.as_deref() == Some("dx12")
            && second_noted.as_deref() == Some("vulkan")
            && saved.as_deref() == Some("vulkan")
            && key_kept
            && ended
            && by_variable.by_variable
            && others_kept
            && !scripted_noted,
        format!(
            "asked {starts:?}; told {notices:?}; noted {first_noted:?} then {second_noted:?}; saved {saved:?}, key kept {key_kept}; ours ended {ended}; another's kept {others_kept}; a script noted {scripted_noted}"
        ),
    )
}
