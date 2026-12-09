// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! FutureTask's original exception construction, preserving target-vs-constructor failure.
use native_future_task_abi::{Failure, GetOutcome, TimedGetOutcome, UncaughtFailure};
use native_throwable_print_abi::Cause;
use native_throwable_reference_sdk::{constructor_result, ConstructorResult};

pub enum Constructed { Target(UncaughtFailure), Failed(UncaughtFailure) }
impl Constructed {
    pub fn into_get(self, target: fn(UncaughtFailure) -> GetOutcome) -> GetOutcome {
        match self {
            Self::Target(original) => target(original),
            Self::Failed(original) => GetOutcome::ConstructionFailure(original),
        }
    }
    pub fn into_timed(self, target: fn(UncaughtFailure) -> TimedGetOutcome) -> TimedGetOutcome {
        match self {
            Self::Target(original) => target(original),
            Self::Failed(original) => TimedGetOutcome::Reported(GetOutcome::ConstructionFailure(original)),
        }
    }
}
unsafe fn completed(result: ConstructorResult) -> Constructed {
    // ConstructorResult.failure, not a branch, class name or diagnostic text, is
    // the canonical producer fact. The adopter owns the capsule, never its borrowed view.
    match constructor_result(result) {
        Ok(target) => Constructed::Target(from_cause(target.into_cause())),
        Err(failure) => Constructed::Failed(from_cause(failure.into_cause())),
    }
}
fn from_cause(cause: Cause) -> UncaughtFailure {
    UncaughtFailure { error: Failure { payload: cause.context,
        destroy: cause.release, describe: cause.describe },
        thread_death: cause.readout.operations.thread_death,
        // These callbacks, when present, address cause.context. Borrowed readout
        // callbacks address readout.context; never substitute one for the other.
        print_stack: cause.print_stack, readout: cause.readout }
}
pub unsafe fn cancelled() -> Constructed {
    completed(crate::native_throwable_sdk_owner::cancellation_exception())
}
pub unsafe fn interrupted() -> Constructed {
    completed(crate::native_throwable_sdk_owner::interrupted_exception())
}
pub unsafe fn timeout() -> Constructed {
    completed(crate::native_throwable_sdk_owner::timeout_exception())
}
pub unsafe fn null_unit() -> Constructed {
    completed(crate::native_throwable_sdk_owner::native_null_pointer_exception_sdk_new())
}
pub unsafe fn execution(source: UncaughtFailure) -> Constructed {
    // Existing canonical Throwable(Throwable) capture/toString/cause order owns
    // source on success and every construction-failure prefix, without recapture.
    completed(crate::native_throwable_sdk_owner::execution_exception(Cause {
        context: source.error.payload, release: source.error.destroy,
        describe: source.error.describe, print_stack: source.print_stack,
        readout: source.readout,
    }))
}
