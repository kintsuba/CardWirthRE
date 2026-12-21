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
    pub(crate) next_last_wait_actions: usize,
    pub(crate) packages: crate::event::ClassicPackageWork,
    pub(crate) scene_changes: usize,
}

pub(crate) const NEXT_EVENT_ACTION_LIMIT: usize = 16_384;
const NEXT_EVENT_TOTAL_ACTION_LIMIT: usize = 8 * NEXT_EVENT_ACTION_LIMIT;

pub(crate) fn valid_next_budget(actions: usize, last_wait_actions: usize) -> bool {
    actions <= NEXT_EVENT_TOTAL_ACTION_LIMIT
        && last_wait_actions <= actions
        && actions - last_wait_actions <= NEXT_EVENT_ACTION_LIMIT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_wait_keeps_both_slice_and_total_limits() {
        let slice = NEXT_EVENT_ACTION_LIMIT;
        let total = NEXT_EVENT_TOTAL_ACTION_LIMIT;
        assert!(valid_next_budget(slice, 0));
        assert!(!valid_next_budget(slice + 1, 0));
        assert!(valid_next_budget(slice + 1, slice));
        assert!(!valid_next_budget(2 * slice + 1, slice));
        assert!(valid_next_budget(total, total - 1));
        assert!(!valid_next_budget(total + 1, total));
        assert!(!valid_next_budget(0, 1));
    }
}
