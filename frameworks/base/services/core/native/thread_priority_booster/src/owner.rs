// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Process-shared owner of Android 14's com.android.server.ThreadPriorityBooster.
use native_framework::native_process_priority::{get_thread_priority, my_tid, set_thread_priority, PriorityError};
use std::{cell::RefCell, collections::HashMap,
    sync::{atomic::{AtomicI32, AtomicU64, Ordering}, Arc, Weak}};

const PRIORITY_NOT_ADJUSTED: i32 = i32::MAX;
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) struct ThreadPriorityBooster {
    id: u64,
    boost_to_priority: AtomicI32,
    // API-34 ENABLE_LOCK_GUARD=false, but the original constructor argument is retained.
    _lock_guard_index: i32,
}

struct PriorityState {
    owner: Weak<ThreadPriorityBooster>,
    tid: i32,
    region_counter: i32,
    prev_priority: i32,
}

thread_local! {
    // Java has one ThreadLocal<PriorityState> per Booster instance. The weak owner lets stale
    // entries be discarded without keeping a dead Booster or introducing a cleanup thread.
    static STATES: RefCell<HashMap<u64, PriorityState>> = RefCell::new(HashMap::new());
}

impl ThreadPriorityBooster {
    pub(crate) fn new(priority: i32, lock_guard_index: i32) -> Arc<Self> {
        Arc::new(Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            boost_to_priority: AtomicI32::new(priority),
            _lock_guard_index: lock_guard_index,
        })
    }

    fn with_state<R>(self: &Arc<Self>, operation: impl FnOnce(&mut PriorityState) -> R) -> R {
        STATES.with(|slot| {
            let mut states = slot.borrow_mut();
            states.retain(|_, state| state.owner.strong_count() != 0);
            let state = states.entry(self.id).or_insert_with(|| PriorityState {
                owner: Arc::downgrade(self),
                tid: my_tid(), region_counter: 0, prev_priority: PRIORITY_NOT_ADJUSTED,
            });
            operation(state)
        })
    }

    pub(crate) fn boost(self: &Arc<Self>) -> Result<(), PriorityError> {
        self.with_state(|state| {
            if state.region_counter == 0 {
                let previous = get_thread_priority(state.tid)?;
                let target = self.boost_to_priority.load(Ordering::SeqCst);
                if previous > target {
                    set_thread_priority(state.tid, target)?;
                    state.prev_priority = previous;
                }
            }
            state.region_counter = state.region_counter.wrapping_add(1);
            Ok(())
        })
    }

    pub(crate) fn reset(self: &Arc<Self>) -> Result<(), PriorityError> {
        self.with_state(|state| {
            state.region_counter = state.region_counter.wrapping_sub(1);
            if state.region_counter == 0 && state.prev_priority != PRIORITY_NOT_ADJUSTED {
                set_thread_priority(state.tid, state.prev_priority)?;
                state.prev_priority = PRIORITY_NOT_ADJUSTED;
            }
            Ok(())
        })
    }

    pub(crate) fn set_boost_to_priority(self: &Arc<Self>, priority: i32) -> Result<(), PriorityError> {
        // Java volatile write precedes the current-thread adjustment and remains on failure.
        self.boost_to_priority.store(priority, Ordering::SeqCst);
        self.with_state(|state| {
            if state.region_counter != 0 {
                let previous = get_thread_priority(state.tid)?;
                if previous != priority { set_thread_priority(state.tid, priority)?; }
            }
            Ok(())
        })
    }
}
