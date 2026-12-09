// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Executors.newSingleThreadExecutor delegate, not a new worker loop.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_core_oj::native_thread_pool_executor::{RustRunnable, RustThreadPool};
use native_framework::native_monitor_client::Monitor;
use native_framework::native_app_search_manager::Executor;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};
type Task = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>;
struct Runnable(Mutex<Option<Task>>);
impl RustRunnable for Runnable {
    fn run(&self) -> Result<(), CallbackFailure> {
        let task = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .expect("same original Runnable consumed once");
        task()
    }
    fn object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let identity = (self as *const Self as usize as u32) & 0x7fff_ffff;
        Ok(format!("{}@{identity:x}", std::any::type_name::<Self>())
            .to_utf16_vec())
    }
}
/// Same original delegated executor allocation, with its shutdown/execute monitor.
pub struct SingleThreadExecutor {
    /// Original delegated executor object's monitor, used by the user instance's
    /// synchronized isShutdown/execute/shutdown blocks, not its pool mainLock.
    pub monitor: Monitor,
    pool: RustThreadPool,
}
impl SingleThreadExecutor {
    /// Original one-core/one-maximum/defaultFactory/LBQ constructor, no eager worker.
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self {
            monitor: Monitor::new(),
            pool: RustThreadPool::lbq_with_default_factory(1, 1, 0)?,
        }))
    }
    /// Original live run-state check, not a local closed flag.
    pub fn is_shutdown(&self) -> bool {
        self.pool.is_shutdown()
    }
    /// Original shutdown under the same delegated object's external monitor.
    pub fn shutdown(&self) -> Result<(), CallbackFailure> {
        self.pool.shutdown()
    }
    /// Original unlocked thirty-second await; its boolean is intentionally unused.
    pub fn await_termination(&self) -> Result<(), CallbackFailure> {
        self.pool.await_termination(30_000_000_000).map(|_| ())
    }
}
impl Executor for SingleThreadExecutor {
    fn execute(&self, task: Task) -> Result<(), CallbackFailure> {
        self.pool
            .execute(Arc::new(Runnable(Mutex::new(Some(task)))))
    }
}
impl Drop for SingleThreadExecutor {
    fn drop(&mut self) {
        // Executors.newSingleThreadExecutor's actual wrapper has finalize() ->
        // super.shutdown(). The worker retains Pool, not this delegate wrapper;
        // releasing the last unreachable wrapper must not strand a core thread.
        // Explicit shutdown/await remains at the original user-stop call sites.
        let _finalizer_completion = self.pool.shutdown();
    }
}
