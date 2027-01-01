use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    hash::{BuildHasher, Hash, Hasher, RandomState},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct State {
    pub version: u32,
    pub seed: u64,
    pub consumed: u64,
}
thread_local! { static STATE: Cell<Option<State>> = const { Cell::new(None) }; }
pub(crate) fn get() -> Option<State> {
    STATE.get()
}
pub(crate) fn set(state: Option<State>) {
    STATE.set(state);
}
pub(crate) fn initial() -> State {
    State {
        version: 1,
        seed: RandomState::new().hash_one(0u8),
        consumed: 0,
    }
}
fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}
pub(crate) enum Dice {
    Normal(RandomState),
    Debug(u64),
}
impl Dice {
    pub(crate) fn new() -> Self {
        if let Some(mut state) = get() {
            state.consumed = state.consumed.wrapping_add(1);
            let seed = mix(state
                .seed
                .wrapping_add(state.consumed.wrapping_mul(0x9e3779b97f4a7c15)));
            set(Some(state));
            Self::Debug(seed)
        } else {
            Self::Normal(RandomState::new())
        }
    }
    pub(crate) fn hash_one<T: Hash>(&self, value: T) -> u64 {
        match self {
            Self::Normal(d) => d.hash_one(value),
            Self::Debug(seed) => {
                // Stable within this replay format; the callers hash only integer dice indices.
                let mut h = std::collections::hash_map::DefaultHasher::new();
                value.hash(&mut h);
                mix(seed ^ h.finish())
            }
        }
    }
}
