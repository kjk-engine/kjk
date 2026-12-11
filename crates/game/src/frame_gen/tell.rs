//! Reports FSR 3.1 frame-generation status, failures, and telemetry to the
//! player, log, crash facts, UI view model, and `DumpFacts`.

use bevy::prelude::*;

use super::{ActiveFrameGen, FrameGenNow, FrameGenStatus};

pub(super) fn tell(
    status: Res<FrameGenStatus>,
    active: Res<ActiveFrameGen>,
    display: Option<Res<crate::display::Display>>,
    told: Option<ResMut<crate::progress::Told>>,
    ui: Option<ResMut<crate::ui_view::Ui>>,
    mut facts: ResMut<console::DumpFacts>,
    mut seen_failures: Local<u32>,
) {
    let wanted = display.as_deref().is_some_and(|d| d.frame_gen.enabled());
    let failure = status.failure();
    let supported = status.supported();

    if let Some(mut ui) = ui {
        if ui.vm.frame_gen_available != supported {
            ui.vm.frame_gen_available = supported;
        }
        let failed = failure.is_some();
        if ui.vm.frame_gen_failed != failed {
            ui.vm.frame_gen_failed = failed;
        }
    }

    if facts.wanted() {
        let state = match status.now(wanted) {
            FrameGenNow::Disabled => "disabled",
            FrameGenNow::Unsupported => "unsupported",
            FrameGenNow::Starting => "starting",
            FrameGenNow::Ready => "ready",
            FrameGenNow::Failed => "failed",
        };
        let telemetry = status.telemetry();
        facts.0.insert(
            "frame_gen".into(),
            serde_json::json!({
                "state": state,
                "wanted": wanted,
                "supported": supported,
                "presenter_attached": active.presenter_attached,
                "action": telemetry.last_action,
                "failures": status.failures(),
                "reason": failure.as_ref().map(|f| f.reason.clone()),
                "presented_fps": telemetry.presented_fps,
                "present_p50_ms": telemetry.present_p50_ms,
                "present_p95_ms": telemetry.present_p95_ms,
                "present_p99_ms": telemetry.present_p99_ms,
                "present_max_ms": telemetry.present_max_ms,
                "generated_frames": telemetry.generated_frames,
                "bypass_frames": telemetry.bypass_frames,
                "reset_frames": telemetry.reset_frames,
            }),
        );
    }

    let failures = status.failures();
    if failures == *seen_failures {
        return;
    }
    *seen_failures = failures;
    let Some(failure) = failure else {
        return;
    };
    warn!(
        target: "display",
        reason = %failure.reason,
        "FSR 3.1 frame generation failed; continuing with normal presentation"
    );
    crate::crash::note_fact(&format!("fsr frame generation failed: {}", failure.reason));
    if let Some(mut told) = told {
        told.notices
            .push(ui::strings::frame_gen_failed_notice(failure.at_start));
    }
}
