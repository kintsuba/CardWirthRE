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
    pub(crate) packages: crate::event::ClassicPackageWork,
    pub(crate) scene_changes: usize,
}
