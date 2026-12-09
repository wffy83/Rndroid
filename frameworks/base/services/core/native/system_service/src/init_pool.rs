// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Producer-owned Runnable body used by the original shared executor.
//! No pool state or duplicate owner lives in this helper.
use std::{sync::Mutex, panic::{catch_unwind, AssertUnwindSafe}};
use std::ffi::c_void;
#[cfg(target_os = "android")]
use std::sync::Arc;
use native_future_task_abi::Completion;
#[cfg(not(target_os = "android"))]
use native_thread_pool_executor_client::Runnable;
#[cfg(target_os = "android")]
use native_framework::native_thread_pool_executor::RustCallable;
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime;
type RunnableBody = Box<dyn FnOnce() -> Completion + Send + 'static>;

#[cfg(target_os = "android")]
struct RunnableOnce(Mutex<Option<RunnableBody>>);
#[cfg(target_os = "android")]
impl RustCallable for RunnableOnce {
    unsafe fn call(&self, _: *const c_void) -> Completion {
        let completion = run_once(&self.0);
        if completion.is_normal() {
            Completion::normal(native_future_task_abi::Value::null())
        } else { completion }
    }
}

/// The producer retains its original once-only Runnable body through the FutureTask.
#[cfg(target_os = "android")]
pub fn owned_user_callable(body: RunnableBody) -> Arc<dyn RustCallable> {
    Arc::new(RunnableOnce(Mutex::new(Some(body))))
}

/// Reuses the existing Runnable.run/release operations for an owner-supplied task body.
/// No submission, pool/state lookup or InitTask side effect occurs here. The consumer retains
/// its own service references and the original FutureTask runner gate invokes the body once.
#[cfg(not(target_os = "android"))]
pub fn owned_user_runnable(body: RunnableBody) -> Runnable {
    Runnable { context: Box::into_raw(Box::new(Mutex::new(Some(body)))).cast(),
        invoke: run_task, release: release_task }
}

// The mature same-owner C operation now borrows only the opaque body prepared by the Rust
// method above. No Rust container is interpreted by the shared Runtime or another producer.
#[cfg(not(target_os = "android"))]
unsafe extern "C" fn run_task(context: *mut c_void, _: *const c_void) -> Completion {
    run_once(&*context.cast::<Mutex<Option<RunnableBody>>>())
}

fn run_once(body: &Mutex<Option<RunnableBody>>) -> Completion {
    let body = body.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()).take()
        .expect("original FutureTask invokes its Runnable once");
    catch_unwind(AssertUnwindSafe(body)).unwrap_or_else(|_| {
        native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "Native Runnable callback panicked"))
            .into_future_completion()
    })
}
#[cfg(not(target_os = "android"))]
unsafe extern "C" fn release_task(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Mutex<Option<RunnableBody>>>()));
}
