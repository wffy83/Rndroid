// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! SystemUI's original PendingTasksContainer; callback and count references remain live.
use native_handler_runtime::CallbackFailure;
use std::sync::{atomic::{AtomicI32, Ordering}, Arc, Mutex, MutexGuard};

/// The original same-image Runnable. No callback ABI or global task registry is introduced.
pub type Runnable = Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>;
type Completion = Arc<Mutex<Option<Runnable>>>;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Original two volatile reference fields, whose referents are separate atomic objects.
pub struct PendingTasksContainer {
    pending_tasks_count: Mutex<Arc<AtomicI32>>,
    completion_callback: Mutex<Completion>,
}
impl PendingTasksContainer {
    /// Original zero-count/null-completion construction, before any task registration.
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            pending_tasks_count: Mutex::new(Arc::new(AtomicI32::new(0))),
            completion_callback: Mutex::new(Arc::new(Mutex::new(None))),
        })
    }
    fn count_reference(&self) -> Arc<AtomicI32> {
        Arc::clone(&lock(&self.pending_tasks_count))
    }
    fn completion_reference(&self) -> Completion {
        Arc::clone(&lock(&self.completion_callback))
    }

    /// Original registerTask. ENABLE_TRACE is false in the source, so name has no effects.
    /// The Runnable rereads the outer volatile fields when RUN, rather than pinning a reset
    /// generation or independently deciding that a screen has drawn.
    pub fn register_task(self: &Arc<Self>, _name: &str) -> Runnable {
        self.count_reference().fetch_add(1, Ordering::SeqCst);
        let owner = Arc::clone(self);
        Arc::new(move || {
            if owner.count_reference().fetch_sub(1, Ordering::SeqCst).wrapping_sub(1) == 0 {
                let completion = owner.completion_reference();
                let callback = lock(&completion).take();
                if let Some(callback) = callback { callback()?; }
            }
            Ok(())
        })
    }

    /// Original reset's publication order: completion reference FIRST, count reference SECOND.
    /// No guard or last callback release runs across the following field publication.
    pub fn reset(&self) {
        let old_completion = {
            let mut field = lock(&self.completion_callback);
            std::mem::replace(&mut *field, Arc::new(Mutex::new(None)))
        };
        let old_count = {
            let mut field = lock(&self.pending_tasks_count);
            std::mem::replace(&mut *field, Arc::new(AtomicI32::new(0)))
        };
        drop(old_count);
        drop(old_completion);
    }

    /// Original set-before-zero-read, followed by same live getAndSet(null). Any callback
    /// failure escapes after removal of that callback; it is not restored or invoked twice.
    pub fn on_tasks_complete(&self, callback: Runnable) -> Result<(), CallbackFailure> {
        let completion = self.completion_reference();
        let previous = lock(&completion).replace(callback);
        drop(previous);
        if self.count_reference().load(Ordering::SeqCst) == 0 {
            let completion = self.completion_reference();
            let callback = lock(&completion).take();
            if let Some(callback) = callback { callback()?; }
        }
        Ok(())
    }
    /// Original live AtomicInteger.get; negative/repeated completions are not clamped.
    pub fn pending_count(&self) -> i32 {
        self.count_reference().load(Ordering::SeqCst)
    }
}
