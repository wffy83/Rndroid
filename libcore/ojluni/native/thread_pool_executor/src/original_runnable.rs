// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The actual Runnable used by ThreadPoolExecutor, including AbortPolicy's Object.toString.
use super::{abi, Run, Task, UncaughtFailure};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::{CallbackFailure, ObjectToken};
use std::{ffi::c_void, panic::{catch_unwind, AssertUnwindSafe}, sync::Arc};

/// A Runnable whose original identity and formatter are visible to the executor.
pub trait ThreadPoolRunnable: Send + Sync + 'static {
    /// Original Runnable.run on the assigned executor Thread.
    fn run(&self) -> Result<(), CallbackFailure>;

    /// Original nullable Object.toString, called if AbortPolicy rejects this task.
    fn object_to_string(&self) -> Result<Option<Vec<u16>>, CallbackFailure>;
}

impl Task {
    /// Retains the actual Runnable and the already accepted enclosing source.
    pub fn with_original_runnable<T: ThreadPoolRunnable>(runnable: Arc<T>, identity: ObjectToken,
        source: &SharedReference,
    ) -> Self {
        let original = abi::Object {
            instance: unsafe { Reference::from_raw_parts(
                Arc::into_raw(runnable.clone()).cast(), retain::<T>, release::<T>,
            ) },
            identity: identity.as_raw(),
            to_string: object_to_string::<T>,
            source: source.as_reference().clone(),
        };
        let body = Run {
            context: Arc::into_raw(runnable).cast_mut().cast(),
            invoke: run::<T>,
            release: release_body::<T>,
        };
        Self(unsafe { abi::native_thread_pool_task_create(body, source.as_reference(), &original) })
    }
}

// API: M:java.lang.Runnable#run()
unsafe extern "C" fn run<T: ThreadPoolRunnable>(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
    let result = catch_unwind(AssertUnwindSafe(|| unsafe { (&*context.cast::<T>()).run() }))
        .unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("ThreadPool Runnable panicked"))));
    match result {
        Ok(()) => UncaughtFailure::success(),
        Err(error) => error.uncaught().unwrap_or_else(|| error.into_future_completion().clone_failure()),
    }
}

// API: M:java.util.concurrent.Executor#execute(Runnable)
unsafe extern "C" fn retain<T: ThreadPoolRunnable>(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<T>()) };
}

// API: M:java.util.concurrent.Executor#execute(Runnable)
unsafe extern "C" fn release<T: ThreadPoolRunnable>(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<T>()) });
}

// API: M:java.util.concurrent.Executor#execute(Runnable)
unsafe extern "C" fn release_body<T: ThreadPoolRunnable>(data: *mut c_void) {
    unsafe { release::<T>(data) };
}

// API: M:java.lang.Object#toString()
unsafe extern "C" fn object_to_string<T: ThreadPoolRunnable>(data: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize),
) -> *mut c_void {
    let result = catch_unwind(AssertUnwindSafe(|| unsafe { (&*data.cast::<T>()).object_to_string() }))
        .unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("ThreadPool Runnable.toString panicked"))));
    match result {
        Ok(text) => {
            if let Some(text) = text { unsafe { receive(output, text.as_ptr(), text.len()) }; }
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}
