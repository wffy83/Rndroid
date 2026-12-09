// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RecentsModel.RECENTS_MODEL_EXECUTOR and original SimpleThreadFactory.
//! Construction creates the shared Core single-thread delegate and starts no worker.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::SourceBinding;
use native_handler_runtime::CallbackFailure;
use native_process_priority_client::set_current_thread_priority_for_callback;
use native_thread_client::{ConstructionError, Thread, ThreadTarget};
use native_thread_pool_executor_client::{SingleThreadExecutor, Task, new_thread_with_setup,
    thread_construction_failure};
use std::sync::{Arc, atomic::{AtomicI32, Ordering}};

pub struct RecentsExecutor {
    executor: SingleThreadExecutor,
    source: SourceBinding,
}

struct SimpleThreadFactory {
    counter: AtomicI32,
    source: SourceBinding,
}

impl RecentsExecutor {
    pub fn new(source: &SourceBinding) -> Result<Arc<Self>, CallbackFailure> {
        let factory = SimpleThreadFactory { counter: AtomicI32::new(0), source: source.clone() };
        // The resident factory retains its weak binding outside invoke and release.
        let executor = SingleThreadExecutor::with_thread_factory(source.weak_owner(),
            move |worker| factory.new_thread(worker)).map_err(|_|
                crate::boundary("same original Recents executor (1,1,0,LBQ) constructor rejected its constant arguments"))?;
        Ok(Arc::new(Self { executor, source: source.clone() }))
    }

    pub fn execute(&self, body: Box<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>)
        -> Result<(), CallbackFailure> {
        let source = self.source.rooted_shared()
            .ok_or_else(|| crate::boundary("Recents executor's original Application source retired"))?;
        let task = Task::from_shared_runnable(&source, body);
        self.executor.execute(&task).map_err(|error| error.into_callback_failure().unwrap_or_else(||
            crate::boundary("original rejected Recents executor AbortPolicy exception is not paired")))
    }
}

impl SimpleThreadFactory {
    fn new_thread(&self, worker: ThreadTarget) -> Result<Thread, CallbackFailure> {
        let source = self.source.rooted_shared().ok_or_else(||
            crate::boundary("Recents SimpleThreadFactory escaped its original Application"))?;
        let number = self.counter.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        let name = format!("TaskThumbnailIconCache-{number}").to_utf16_vec();
        new_thread_with_setup(&name, 0, &source, worker, || set_current_thread_priority_for_callback(10)).map_err(|error|
            thread_construction_failure(error, |error| CallbackFailure::new(OriginalConstruction(error))))
    }
}

#[derive(Debug)]
struct OriginalConstruction(ConstructionError);
impl std::fmt::Display for OriginalConstruction {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Original Thread constructor failure (readout unavailable, code {})", self.0.code())
    }
}
impl std::error::Error for OriginalConstruction {}
