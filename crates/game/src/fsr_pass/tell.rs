//! What the player, the log and a bug report learn when FSR fails.

use bevy::prelude::*;

use super::{FsrNow, FsrStatus};
use crate::temporal::{Antialias, Temporal, Upscaler, own_upscaler};

/// Tells of a new failure of FSR once: a warning with the reason in the
/// log, a line in the facts a crash and a bug report carry, and a notice
/// on the screen. Marks the FSR choices in Options while FSR stands
/// failed, and keeps the dump's `fsr` fact.
pub(super) fn tell(
    status: Res<FsrStatus>,
    temporal: Res<Temporal>,
    told: Option<ResMut<crate::progress::Told>>,
    ui: Option<ResMut<crate::ui_view::Ui>>,
    mut facts: ResMut<console::DumpFacts>,
    mut seen: Local<u32>,
) {
    let failure = status.failure();
    if let Some(mut ui) = ui
        && ui.vm.fsr_failed != failure.is_some()
    {
        ui.vm.fsr_failed = failure.is_some();
    }
    // What draws while FSR cannot: TAA or kjk's upscaler at FSR's size.
    let fallback = match temporal.asked {
        Antialias::Upscale(Upscaler::Fsr, scale) => own_upscaler(scale),
        _ => Antialias::Taa,
    };
    if facts.wanted() {
        let state = match status.now() {
            FsrNow::Ready => "ready",
            FsrNow::Starting => "starting",
            FsrNow::Failed => "failed",
        };
        facts.0.insert(
            "fsr".into(),
            serde_json::json!({
                "state": state,
                "holds_context": status.holds_context(),
                "failures": status.failures(),
                "reason": failure.as_ref().map(|failure| failure.reason.clone()),
                "fallback": failure.as_ref().map(|_| fallback.name()),
            }),
        );
    }
    let failures = status.failures();
    if failures == *seen {
        return;
    }
    *seen = failures;
    let Some(failure) = failure else {
        return;
    };
    warn!(
        target: "display",
        reason = %failure.reason,
        "FSR failed, so the game draws with {} instead",
        fallback.name(),
    );
    crate::crash::note_fact(&format!(
        "fsr failed, {} draws instead: {}",
        fallback.name(),
        failure.reason
    ));
    if let Some(mut told) = told {
        let label = ui::screens::options::antialias_label(fallback.name());
        told.notices
            .push(ui::strings::fsr_failed_notice(failure.at_start, label));
    }
}
