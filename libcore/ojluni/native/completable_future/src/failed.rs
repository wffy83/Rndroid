// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CompletableFuture.failedFuture's already-completed exceptional result. It owns the
//! original Throwable and shares the same Framework CompletableFuture owner.
//! General stages, completion callbacks and waiting on incomplete futures are not admitted.
use native_future_task_abi::{Completion, Failure, GetOutcome, UncaughtFailure};
use native_throwable_print_abi::Cause;
use native_throwable_reference_sdk::constructor_result;
#[cfg(not(native_framework_libcore))]
use native_core_oj::native_throwable_sdk_owner;
use std::sync::Arc;

/// One original exceptional CompletableFuture result. Clones preserve its identity/cause.
#[derive(Clone)]
pub struct FailedFuture(Arc<Completion>);

/// Reached failedFuture(new IllegalStateException("worker shutdown")). The producer has
/// already built the original exception. No executor, callback or thread runs here.
pub fn failed_future(result: Completion) -> FailedFuture {
    assert!(!result.is_normal(), "failedFuture requires its producer Throwable");
    FailedFuture(Arc::new(result))
}

impl FailedFuture {
    /// Original cancel(false) after result publication cannot change this terminal result.
    pub fn cancel_without_interrupt(&self) -> bool { false }

    /// The completed fast get path does not test/clear the caller's interrupted flag.
    /// reportGet builds a fresh ExecutionException with the SAME IllegalStateException
    /// cause on each call; it never captures or reclassifies that stored source.
    pub fn get(&self) -> GetOutcome {
        let source = self.0.clone_failure();
        // reportGet uses Throwable(Throwable): construction captures its own stack and
        // invokes the original cause's toString. The canonical constructor consumes
        // the same source on every success/failure prefix, including opaque Native CF.
        let result = unsafe { constructor_result(crate::native_throwable_sdk_owner::execution_exception(Cause {
            context: source.error.payload, release: source.error.destroy,
            describe: source.error.describe, print_stack: source.print_stack,
            readout: source.readout,
        })) };
        let (cause, constructed) = match result {
            Ok(target) => (target.into_cause(), true),
            Err(failure) => (failure.into_cause(), false),
        };
        let failure = UncaughtFailure { error: Failure {
            payload: cause.context, destroy: cause.release, describe: cause.describe },
            thread_death: cause.readout.operations.thread_death,
            print_stack: cause.print_stack, readout: cause.readout };
        if constructed { GetOutcome::Execution(failure) }
        else { GetOutcome::ConstructionFailure(failure) }
    }
}
