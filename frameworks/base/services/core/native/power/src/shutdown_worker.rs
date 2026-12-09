// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The one ShutdownThread worker, created and started on PMS's UI Runnable.

use crate::native_power::shutdown::ShutdownWorkerEffects;
use native_framework::native_handler_runtime::CallbackFailure;
use native_thread_client::{Failure, Run, Thread, UncaughtFailure};
use native_throwable_print_abi::{BorrowedException, CallResult, FormatCode, PrintStreamOrWriter};
use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};

type Work = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>;

struct WorkerTask(Mutex<Option<Work>>);

unsafe extern "C" fn release_task(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<WorkerTask>()));
}

unsafe extern "C" fn release_failure(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<CallbackFailure>()));
}

unsafe extern "C" fn describe_failure(
    context: *const c_void,
    output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize),
) {
    let description = (*context.cast::<CallbackFailure>()).to_string();
    emit(output, description.as_ptr(), description.len());
}

unsafe extern "C" fn print_unavailable(
    _: *const c_void,
    _: *const PrintStreamOrWriter,
) -> CallResult {
    CallResult::FormatCode(FormatCode::UnsupportedReadout)
}

pub(in crate::native_power) fn uncaught(failure: CallbackFailure) -> UncaughtFailure {
    if let Some(original) = failure.uncaught() {
        return original;
    }
    // Preserve the producer's owned failure and state honestly that it supplied
    // no Throwable stack/readout. ThreadGroup still sees a failing thread.
    UncaughtFailure {
        error: Failure {
            payload: Box::into_raw(Box::new(failure)).cast(),
            destroy: Some(release_failure),
            describe: Some(describe_failure),
        },
        thread_death: false,
        print_stack: Some(print_unavailable),
        readout: BorrowedException::UNAVAILABLE,
    }
}

unsafe extern "C" fn run_task(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
    let task = &*context.cast::<WorkerTask>();
    let work = task
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .expect("ShutdownThread worker runs once");
    match work() {
        Ok(()) => UncaughtFailure::success(),
        Err(failure) => uncaught(failure),
    }
}

#[derive(Debug)]
struct WorkerStartFailure {
    stage: &'static str,
    code: i32,
    native_error: i32,
}

impl std::fmt::Display for WorkerStartFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            output,
            "ShutdownThread {} failed: code={}, native_error={}",
            self.stage, self.code, self.native_error
        )
    }
}

impl std::error::Error for WorkerStartFailure {}

pub struct NativeShutdownThreadWorker;

impl ShutdownWorkerEffects for NativeShutdownThreadWorker {
    fn start_shutdown_worker(&self, work: Work) -> Result<(), CallbackFailure> {
        let run = Run {
            context: Box::into_raw(Box::new(WorkerTask(Mutex::new(Some(work))))).cast(),
            invoke: run_task,
            release: release_task,
        };
        // Java's static ShutdownThread instance is started only once. The
        // process-wide started guard in the coordinator preserves that lifetime.
        let thread = match unsafe { Thread::create_unnamed(Some(run)) } {
            Ok(thread) => thread,
            Err(error) => {
                unsafe { release_task(run.context) };
                return Err(match error.uncaught() {
                    Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                    None => CallbackFailure::new(WorkerStartFailure {
                        stage: "construction",
                        code: error.code(),
                        native_error: 0,
                    }),
                });
            }
        };
        let result = unsafe { thread.start() };
        if result.code == 0 {
            Ok(())
        } else {
            Err(
                match native_thread_client::start_failure_uncaught(&result) {
                    Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                    None => CallbackFailure::new(WorkerStartFailure {
                        stage: "start",
                        code: result.code,
                        native_error: result.native_error,
                    }),
                },
            )
        }
    }
}
