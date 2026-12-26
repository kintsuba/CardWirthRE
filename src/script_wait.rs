//! Client-driven presentation boundary for positive authored script waits.
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScriptWait {
    pub(crate) id: u64,
    pub(crate) millis: u64,
}

impl ScriptWait {
    pub(crate) fn new(millis: u64) -> Self {
        // IDs distinguish a resumed wait from the next one, including after abort/start
        // on the same JSONL connection. They are not serialized in a checkpoint.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            millis,
        }
    }

    pub(crate) fn view(self) -> Value {
        json!({
            "phase": "wait", "finished": false, "can_save": false,
            "wait_id": self.id, "wait_ms": self.millis,
        })
    }
}

#[derive(Clone, Default)]
pub(crate) struct Work {
    pub(crate) actions: usize,
    pub(crate) last_wait_actions: usize,
    pub(crate) packages: crate::event::ClassicPackageWork,
    pub(crate) scene_changes: usize,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct SavedWork {
    actions: usize,
    last_wait_actions: usize,
    scene_changes: usize,
}
impl SavedWork {
    pub(crate) fn capture(work: &Work) -> Self {
        Self { actions: work.actions, last_wait_actions: work.last_wait_actions, scene_changes: work.scene_changes }
    }
    pub(crate) fn restore(self) -> Result<Work, String> {
        if !valid_event_budget(self.actions, self.last_wait_actions) || self.scene_changes > SCENE_CHANGE_LIMIT {
            return Err("invalid checkpoint event work budget".into());
        }
        Ok(Work { actions: self.actions, last_wait_actions: self.last_wait_actions,
            scene_changes: self.scene_changes, ..Default::default() })
    }
}

// Runtime safety budgets, not scenario-format constraints.
// Slice: uninterrupted execution. Total: includes actual presentation waits.
pub(crate) const EVENT_ACTION_LIMIT: usize = 131_072;
pub(crate) const EVENT_TOTAL_ACTION_LIMIT: usize = 8 * EVENT_ACTION_LIMIT;
// Root frame is at depth zero; only actual return frames increase the depth.
pub(crate) const EVENT_CALL_DEPTH_LIMIT: usize = 256;
pub(crate) const SCENE_CHANGE_LIMIT: usize = 256;

pub(crate) fn valid_event_budget(actions: usize, last_wait_actions: usize) -> bool {
    actions <= EVENT_TOTAL_ACTION_LIMIT
        && last_wait_actions <= actions
        && actions - last_wait_actions <= EVENT_ACTION_LIMIT
}

impl Work {
    pub(crate) fn charge_action(&mut self, error: &str) -> Result<(), String> {
        self.actions += 1;
        if !valid_event_budget(self.actions, self.last_wait_actions) {
            return Err(error.into());
        }
        Ok(())
    }

    pub(crate) fn start_slice(&mut self) {
        self.last_wait_actions = self.actions;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_wait_keeps_both_slice_and_total_limits() {
        let slice = EVENT_ACTION_LIMIT;
        let total = EVENT_TOTAL_ACTION_LIMIT;
        assert!(valid_event_budget(slice, 0));
        assert!(!valid_event_budget(slice + 1, 0));
        assert!(valid_event_budget(slice + 1, slice));
        assert!(!valid_event_budget(2 * slice + 1, slice));
        assert!(valid_event_budget(total, total - 1));
        assert!(!valid_event_budget(total + 1, total));
        assert!(!valid_event_budget(0, 1));
    }
}
