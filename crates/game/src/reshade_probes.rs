//! The probes of kjk's ReShade support (`kjk sim probes`, group "reshade"):
//! what the overlay does to the cursor and the mouse, and when the overlay
//! cameras keep the world's depth. ReShade itself runs only on Windows, so
//! these set the overlay's state by hand.

use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use sim::probe::{Checks, check};

use super::*;

pub fn probes() -> Checks {
    vec![
        ("reshade overlay cursor", cursor_decision()),
        ("reshade overlay cursor in play", cursor_in_play()),
        ("reshade overlay mouse", mouse_dropped()),
        ("reshade depth switch", depth_switch()),
        ("reshade depth limits", depth_limits()),
        ("reshade depth rescale gating", depth_rescale_gating()),
        (
            "external upscaler module classification",
            external_modules(),
        ),
        ("external overlay key toggle", overlay_key_toggle()),
    ]
}

/// The overlay opens for two frames and closes: the cursor is free while it
/// is open, play decides again the frame it closes, and goes on after.
fn cursor_decision() -> Result<String, String> {
    use OverlayCursor::{Decide, Free, Leave};
    let mut was = false;
    let frames = [false, true, true, false, false].map(|open| overlay_cursor(open, &mut was));
    check(
        frames == [Leave, Free, Free, Decide, Leave],
        format!("{frames:?}"),
    )
}

/// The cursor after three frames of `grab_cursor`, with ReShade's overlay
/// closed, open and closed again. `screen` and `talking` are whether a
/// screen is open and whether a conversation runs in each frame.
fn cursor_after(screen: [bool; 3], talking: [bool; 3]) -> Option<(CursorGrabMode, bool)> {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(crate::scene::Headless(false))
        .init_resource::<crate::swallow::Swallowed>()
        .init_resource::<crate::ui_view::UiOpen>()
        .init_resource::<crate::dialogue_view::ReplyInput>()
        .init_resource::<crate::sim_host::CursorState>()
        .init_resource::<Overlay>()
        .add_systems(Update, crate::sim_host::grab_cursor);
    let window = app
        .world_mut()
        .spawn((
            CursorOptions {
                grab_mode: CursorGrabMode::Locked,
                visible: false,
                ..default()
            },
            PrimaryWindow,
        ))
        .id();
    for (frame, open) in [false, true, false].into_iter().enumerate() {
        let world = app.world_mut();
        world.resource_mut::<Overlay>().0 = open;
        world.resource_mut::<crate::ui_view::UiOpen>().is_open = screen[frame];
        world
            .resource_mut::<crate::dialogue_view::ReplyInput>()
            .active = talking[frame];
        app.update();
    }
    let cursor = app.world().get::<CursorOptions>(window)?;
    Some((cursor.grab_mode, cursor.visible))
}

/// Overlay closed, open, closed. In play the cursor is held and hidden
/// again after. A screen that opened while the overlay was open, or a
/// conversation, leaves it free and shown.
fn cursor_in_play() -> Result<String, String> {
    let held = (CursorGrabMode::Locked, false);
    let free = (CursorGrabMode::None, true);
    let cases = [
        ("play", [false; 3], [false; 3], held),
        (
            "a screen opened meanwhile",
            [false, true, true],
            [false; 3],
            free,
        ),
        ("a conversation", [false; 3], [true; 3], free),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(name, screen, talking, wanted)| {
            let got = cursor_after(*screen, *talking);
            (got != Some(*wanted)).then(|| format!("{name}: {got:?}, not {wanted:?}"))
        })
        .collect();
    check(
        wrong.is_empty(),
        if wrong.is_empty() {
            "the cursor is held after the overlay in play, and free after it with a screen \
             open or in a conversation"
                .into()
        } else {
            wrong.join("; ")
        },
    )
}

/// The frame's mouse input after `drop_mouse` with the overlay `open`: the
/// motion, the scroll, whether the left button is held, and the number of
/// mouse messages left.
fn mouse_after(open: bool) -> (Vec2, Vec2, bool, usize) {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(Overlay(open))
        .insert_resource(AccumulatedMouseMotion {
            delta: Vec2::new(3.0, 4.0),
        })
        .insert_resource(AccumulatedMouseScroll {
            delta: Vec2::new(0.0, 1.0),
            ..default()
        })
        .init_resource::<ButtonInput<MouseButton>>()
        .add_message::<MouseMotion>()
        .add_message::<MouseWheel>()
        .add_message::<MouseButtonInput>()
        .add_message::<CursorMoved>()
        .add_systems(Update, drop_mouse.run_if(overlay_open));
    let world = app.world_mut();
    world
        .resource_mut::<ButtonInput<MouseButton>>()
        .press(MouseButton::Left);
    world.write_message(MouseMotion {
        delta: Vec2::new(3.0, 4.0),
    });
    world.write_message(MouseWheel {
        unit: bevy::input::mouse::MouseScrollUnit::Line,
        x: 0.0,
        y: 1.0,
        window: Entity::PLACEHOLDER,
        phase: bevy::input::touch::TouchPhase::Moved,
    });
    world.write_message(MouseButtonInput {
        button: MouseButton::Left,
        state: bevy::input::ButtonState::Pressed,
        window: Entity::PLACEHOLDER,
    });
    world.write_message(CursorMoved {
        window: Entity::PLACEHOLDER,
        position: Vec2::ONE,
        delta: None,
    });
    world.run_schedule(Update);
    let world = app.world();
    let messages = world.resource::<Messages<MouseMotion>>().len()
        + world.resource::<Messages<MouseWheel>>().len()
        + world.resource::<Messages<MouseButtonInput>>().len()
        + world.resource::<Messages<CursorMoved>>().len();
    (
        world.resource::<AccumulatedMouseMotion>().delta,
        world.resource::<AccumulatedMouseScroll>().delta,
        world
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Left),
        messages,
    )
}

/// The overlay open, the frame's mouse input is gone. Closed, it is all
/// still there.
fn mouse_dropped() -> Result<String, String> {
    let (open, closed) = (mouse_after(true), mouse_after(false));
    check(
        open == (Vec2::ZERO, Vec2::ZERO, false, 0)
            && closed == (Vec2::new(3.0, 4.0), Vec2::new(0.0, 1.0), true, 4),
        format!(
            "(motion, scroll, left held, messages) with the overlay open {open:?}, closed \
             {closed:?}"
        ),
    )
}

/// The overlay cameras keep the world's depth when ReShade is loaded, and
/// `KJK_RESHADE_DEPTH` turns that on or off whatever ReShade does.
fn depth_switch() -> Result<String, String> {
    let cases = [
        (None, false, false),
        (None, true, true),
        (Some("1"), false, true),
        (Some("0"), true, false),
        (Some("yes"), true, true),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter(|(env, loaded, wanted)| keeps_depth_choice(*env, *loaded) != *wanted)
        .map(|case| format!("{case:?}"))
        .collect();
    check(
        wrong.is_empty(),
        format!("cases (KJK_RESHADE_DEPTH, loaded, kept) that are wrong: {wrong:?}"),
    )
}

/// Depth effects work under Off, TAA, DLAA, and upscaled TAA/DLSS (which
/// rescale depth in `rescale_depth`). Only MSAA 2/4 remains incompatible.
fn depth_limits() -> Result<String, String> {
    use crate::temporal::{Scale, Upscaler};
    let cases = [
        (Antialias::Msaa(1), true),
        (Antialias::Taa, true),
        (Antialias::Upscale(Upscaler::Dlss, Scale::Full), true),
        (Antialias::Upscale(Upscaler::Taa, Scale::Performance), true),
        (Antialias::Upscale(Upscaler::Dlss, Scale::Quality), true),
        (Antialias::Msaa(2), false),
        (Antialias::Msaa(4), false),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter(|(used, works)| depth_limit(*used).is_none() != *works)
        .map(|case| format!("{case:?}"))
        .collect();
    check(
        wrong.is_empty(),
        format!("choices (anti-aliasing, depth works) that are wrong: {wrong:?}"),
    )
}

/// `should_rescale_depth` activates only when ReShade keeps depth, MSAA is off,
/// prepass depth exists, and the camera draws at a sub-viewport resolution.
fn depth_rescale_gating() -> Result<String, String> {
    let full = UVec2::new(1920, 1080);
    let drawn = UVec2::new(1114, 626);
    let cases = [
        (
            "upscaled with reshade",
            true,
            drawn,
            full,
            Msaa::Off,
            true,
            true,
        ),
        ("reshade off", false, drawn, full, Msaa::Off, true, false),
        (
            "native resolution",
            true,
            full,
            full,
            Msaa::Off,
            true,
            false,
        ),
        (
            "msaa enabled",
            true,
            drawn,
            full,
            Msaa::Sample4,
            true,
            false,
        ),
        (
            "no prepass depth",
            true,
            drawn,
            full,
            Msaa::Off,
            false,
            false,
        ),
        (
            "zero drawn",
            true,
            UVec2::ZERO,
            full,
            Msaa::Off,
            true,
            false,
        ),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter(|(_, keeps, d, f, msaa, prepass, want)| {
            should_rescale_depth(*keeps, *d, *f, *msaa, *prepass) != *want
        })
        .map(|(name, ..)| (*name).to_owned())
        .collect();
    check(wrong.is_empty(), format!("wrong gating cases: {wrong:?}"))
}

fn external_modules() -> Result<String, String> {
    let none = classify_external_modules(&["kernel32.dll", "dxgi.dll"], false, false);
    let ini_proxy = classify_external_modules(&["dxgi.dll"], true, false);
    let file_nr = classify_external_modules(&["dxgi.dll"], true, true);
    let dlls = classify_external_modules(
        &["OptiScaler.dll", "nvngx_dlssnr.dll", "NVNGX_DLSSG.DLL"],
        false,
        false,
    );
    let aa_off_alias = Antialias::named("off") == Antialias::Msaa(1)
        && Antialias::named("OFF") == Antialias::Msaa(1)
        && Antialias::Msaa(1).name() == "1";
    let ok = none == ExternalUpscalers::default()
        && ini_proxy
            == ExternalUpscalers {
                optiscaler: true,
                dlss_nr: false,
                dlss_fg: false,
            }
        && file_nr
            == ExternalUpscalers {
                optiscaler: true,
                dlss_nr: true,
                dlss_fg: false,
            }
        && dlls
            == ExternalUpscalers {
                optiscaler: true,
                dlss_nr: true,
                dlss_fg: true,
            }
        && aa_off_alias;
    check(
        ok,
        format!(
            "none={none:?}, ini={ini_proxy:?}, file_nr={file_nr:?}, dlls={dlls:?}, aa_off_alias={aa_off_alias}"
        ),
    )
}

fn overlay_key_toggle() -> Result<String, String> {
    use crate::visual_settings::{OverlayKey, VisualSettings};

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<Reshade>()
        .init_resource::<Overlay>()
        .insert_resource(ButtonInput::<KeyCode>::default())
        .insert_resource(VisualSettings {
            overlay_key: OverlayKey::Insert,
            ..VisualSettings::default()
        })
        .add_systems(Update, sync_overlay);

    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Insert);
    app.update();
    let opened = app.world().resource::<Overlay>().0;

    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .reset_all();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Insert);
    app.update();
    let closed = !app.world().resource::<Overlay>().0;

    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .reset_all();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Insert);
    app.update();
    let reopened = app.world().resource::<Overlay>().0;

    app.world_mut().resource_mut::<VisualSettings>().overlay_key = OverlayKey::Off;
    app.update();
    let cleared_off = !app.world().resource::<Overlay>().0;

    let codes_ok = overlay_key_code(OverlayKey::Off).is_none()
        && overlay_key_code(OverlayKey::Insert) == Some(KeyCode::Insert)
        && overlay_key_code(OverlayKey::Home) == Some(KeyCode::Home)
        && overlay_key_code(OverlayKey::F11) == Some(KeyCode::F11);

    check(
        opened && closed && reopened && cleared_off && codes_ok,
        format!(
            "opened={opened}, closed={closed}, reopened={reopened}, cleared_off={cleared_off}, codes_ok={codes_ok}"
        ),
    )
}
