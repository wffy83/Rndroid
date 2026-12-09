// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Each original ShortcutPackageItem's BitmapSaver owns one shared-Runtime TPE.
use crate::native_shortcut_state::ShortcutError;
#[cfg(native_services_image)]
use native_framework::native_count_down_latch::CountDownLatch;
#[cfg(not(native_services_image))]
use native_count_down_latch_client::CountDownLatch;
use native_handler_runtime::CallbackFailure;
#[cfg(native_services_image)]
use native_framework::native_thread_pool_executor::{RunnableTask, RustThreadPool as ThreadPool,
    native_thread_client::{RustRun, UncaughtFailure}};
#[cfg(not(native_services_image))]
use native_thread_pool_executor_client::{Completion, FixedThreadPool as ThreadPool, Task, Value};
use std::sync::{Arc, Mutex};

type Body = Box<dyn FnOnce() + Send + 'static>;

#[cfg(native_services_image)]
struct SaveTask(Mutex<Option<Body>>);

#[cfg(native_services_image)]
impl RustRun for SaveTask {
    unsafe fn run(&self, _: *const std::ffi::c_void) -> UncaughtFailure {
        let body = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(body) = body { body(); }
        UncaughtFailure::success()
    }
}

fn rejected_save() -> ShortcutError {
    ShortcutError::Dependency("NativeBoundary: original TPE rejection Throwable unavailable".into())
}


/// Original ThreadPoolExecutor(0, 1, 60 seconds, LinkedBlockingQueue), default ThreadFactory.
/// Neither this owner nor a PackageItem allocates a private worker or work queue.
pub(in crate::native_shortcut_state) struct BitmapSaver { executor: ThreadPool }
impl std::fmt::Debug for BitmapSaver {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("ShortcutBitmapSaver")
    }
}
impl BitmapSaver {
    pub(in crate::native_shortcut_state) fn new() -> Arc<Self> {
        // Constants from the original field initializer; no worker starts here.
        // Runtime constructs its default ThreadFactory on the actual current Thread/group.
        #[cfg(native_services_image)]
        let executor = ThreadPool::lbq_with_default_factory(0, 1, 60_000_000_000)
            .expect("valid original ShortcutBitmapSaver pool configuration");
        #[cfg(not(native_services_image))]
        let executor = unsafe { ThreadPool::lbq_with_default_factory(0, 1, 60_000_000_000) }
            .expect("valid original ShortcutBitmapSaver pool configuration");
        Arc::new(Self { executor })
    }

    #[cfg(native_services_image)]
    pub(in crate::native_shortcut_state) fn execute(&self, body: Body) -> Result<(), ShortcutError> {
        let task = RunnableTask::new(Arc::new(SaveTask(Mutex::new(Some(body)))));
        match self.executor.execute_task(&task) {
            Ok(true) => Ok(()),
            Ok(false) => Err(rejected_save()),
            Err(original) => Err(ShortcutError::Original(unsafe {
                CallbackFailure::from_uncaught(original)
            })),
        }
    }

    #[cfg(not(native_services_image))]
    pub(in crate::native_shortcut_state) fn execute(&self, body: Body) -> Result<(), ShortcutError> {
        // This is only the submitted Runnable's owned capture, not a second executor.
        let body = Mutex::new(Some(body));
        let task = unsafe { Task::from_runnable_body(Box::new(move |_| {
            let body = body.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
            if let Some(body) = body { body(); }
            Completion::normal(Value::null())
        })) };
        self.executor.execute(&task).map_err(|error| {
            match error.into_uncaught() {
                Some(original) => ShortcutError::Original(unsafe {
                    CallbackFailure::from_uncaught(original)
                }),
                None => rejected_save(),
            }
        })
    }

    pub(in crate::native_shortcut_state) fn wait_for_all_saves(&self) -> Result<bool, ShortcutError> {
        let latch = Arc::new(CountDownLatch::one());
        let signal = latch.clone();
        // execute is outside the original InterruptedException catch; rejection escapes.
        self.execute(Box::new(move || signal.count_down()))?;
        match latch.await_nanos_interruptibly(5_000_000_000) {
            Ok(done) => Ok(done),
            // Original catch consumes the exception and does not re-interrupt.
            Err(_interrupted) => { log::warn!("interrupted"); Ok(false) },
        }
    }
}
