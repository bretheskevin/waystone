//! Sync progress as Tauri events: `sync://started`, `sync://item`, `sync://finished`.

use serde::Serialize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter};
use waystone_core::model::NormalizedSave;
use waystone_sync::engine::{SyncPhase, SyncProgressSink, SyncSummary};

pub const EVENT_STARTED: &str = "sync://started";
pub const EVENT_ITEM: &str = "sync://item";
pub const EVENT_FINISHED: &str = "sync://finished";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartedPayload {
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemPayload {
    pub index: usize,
    pub total: usize,
    pub name: String,
    pub phase: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FinishedPayload {
    pub pushed: usize,
    pub pulled: usize,
    pub in_sync: usize,
    pub conflicts: usize,
    pub errors: usize,
    pub error_messages: Vec<String>,
    pub cancelled: bool,
    pub headline: String,
    /// True for runs the auto sync service started (the window stays quiet when they did nothing).
    pub auto: bool,
}

pub fn phase_id(phase: SyncPhase) -> &'static str {
    match phase {
        SyncPhase::Pushing => "pushing",
        SyncPhase::Pulling => "pulling",
        SyncPhase::Restoring => "restoring",
    }
}

pub fn item_payload(index: usize, total: usize, name: &str, phase: SyncPhase) -> ItemPayload {
    ItemPayload {
        index,
        total,
        name: name.to_string(),
        phase: phase_id(phase),
    }
}

pub fn finished_payload(summary: &SyncSummary, auto: bool) -> FinishedPayload {
    FinishedPayload {
        pushed: summary.pushed,
        pulled: summary.pulled,
        in_sync: summary.in_sync,
        conflicts: summary.conflicts,
        errors: summary.errors,
        error_messages: summary.error_messages.clone(),
        cancelled: summary.cancelled,
        headline: summary.headline(),
        auto,
    }
}

/// Streams the engine's progress to the window; a cancel takes effect after the current save.
pub struct TauriSink {
    app: AppHandle,
    cancel: Arc<AtomicBool>,
    /// Started by the auto sync service rather than by the window.
    auto: bool,
}

impl TauriSink {
    /// The sink of a new run: clears the cancel request a previous run may have left.
    pub fn for_run(app: AppHandle, cancel: &Arc<AtomicBool>, auto: bool) -> Arc<Self> {
        cancel.store(false, Ordering::SeqCst);
        Arc::new(Self {
            app,
            cancel: Arc::clone(cancel),
            auto,
        })
    }

    fn emit<T: Serialize + Clone>(&self, event: &str, payload: T) {
        if let Err(e) = self.app.emit(event, payload) {
            log::warn!("[sync] emitting {event} failed: {e}");
        }
    }

    pub fn finished(&self, summary: &SyncSummary) {
        self.emit(EVENT_FINISHED, finished_payload(summary, self.auto));
    }
}

impl SyncProgressSink for TauriSink {
    fn started(&self, total: usize) {
        log::info!(
            "[sync] progress: {}",
            waystone_desktop::cli::started_line(total)
        );
        self.emit(EVENT_STARTED, StartedPayload { total });
    }

    fn item(&self, index: usize, total: usize, save: &NormalizedSave, phase: SyncPhase) {
        let payload = item_payload(index, total, &save.id.game.display_name, phase);
        log::info!(
            "[sync] progress: {}/{total} {} {}",
            index + 1,
            payload.phase,
            payload.name
        );
        self.emit(EVENT_ITEM, payload);
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn item_payload_serializes_with_the_phase_id() {
        let p = item_payload(2, 5, "Zelda", SyncPhase::Pulling);
        assert_eq!(
            serde_json::to_value(p).unwrap(),
            json!({"index": 2, "total": 5, "name": "Zelda", "phase": "pulling"})
        );
        assert_eq!(phase_id(SyncPhase::Pushing), "pushing");
        assert_eq!(phase_id(SyncPhase::Restoring), "restoring");
    }

    #[test]
    fn started_payload_serializes_total() {
        assert_eq!(
            serde_json::to_value(StartedPayload { total: 3 }).unwrap(),
            json!({"total": 3})
        );
    }

    #[test]
    fn finished_payload_copies_the_summary_and_its_headline() {
        let s = SyncSummary {
            pushed: 1,
            pulled: 2,
            in_sync: 3,
            conflicts: 1,
            errors: 1,
            error_messages: vec!["boom".into()],
            cancelled: true,
        };
        let v = serde_json::to_value(finished_payload(&s, false)).unwrap();
        assert_eq!(
            v,
            json!({
                "pushed": 1, "pulled": 2, "inSync": 3, "conflicts": 1, "errors": 1,
                "errorMessages": ["boom"], "cancelled": true, "headline": s.headline(),
                "auto": false
            })
        );
    }

    #[test]
    fn finished_payload_flags_automatic_runs() {
        let v = serde_json::to_value(finished_payload(&SyncSummary::default(), true)).unwrap();
        assert_eq!(v["auto"], json!(true));
    }
}
