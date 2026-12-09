// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AltResult/UniAccept completion fields for the selected AppSearch
//! stages. They use the same CompletableFuture result/stack owner as waiting
//! callers; no executor, global future registry or replacement thread exists.
use super::CompletableFuture;
use native_throwable_reference_sdk::{constructor_result, Throwable};
#[cfg(not(native_framework_libcore))]
use native_core_oj::native_throwable_sdk_owner;
use native_throwable_print_abi::{BorrowedException, Cause};
use native_future_task_abi::Completion;
use std::sync::Arc;

/// Exceptional result with its producer-issued original object. The two
/// concrete kernel-created classes are tagged at construction, not recognized
/// by class-name text. Other actual Throwable producers keep their own facts.
#[derive(Clone)]
pub struct Exceptional { fields: Arc<ExceptionalFields> }
struct ExceptionalFields {
    original: Original,
    kind: ExceptionKind,
}
enum ExceptionKind { Original, Completion(Exceptional), Execution(Exceptional), Cancellation, Interrupted, NativeBoundary }
enum Original { Object(Throwable), Completion(Completion) }
impl Exceptional {
    /// An original consumer/constructor-produced Throwable, without wrapping.
    pub fn original(original: Throwable) -> Self {
        Self { fields: Arc::new(ExceptionalFields { original: Original::Object(original),
            kind: ExceptionKind::Original }) }
    }
    /// Adopts an existing producer completion. An opaque Native failure is not
    /// a Throwable and is returned unchanged for explicit boundary diagnosis.
    pub fn from_completion(original: Completion) -> Result<Self, Completion> {
        if original.is_normal() { return Err(original); }
        let failure = original.clone_failure();
        let known = !failure.readout.context.is_null();
        if let Some(release) = failure.error.destroy { unsafe { release(failure.error.payload); } }
        if !known { return Err(original); }
        Ok(Self { fields: Arc::new(ExceptionalFields { original: Original::Completion(original),
            kind: ExceptionKind::Original }) })
    }
    /// A Rust callback's explicit unpaired/native diagnosis stays a native
    /// failure in the same completion carrier. It is never a fabricated Java
    /// Throwable or CompletionException and reportGet returns it unchanged.
    pub fn from_stage_failure(original: Completion) -> Result<Self, Completion> {
        match Self::from_completion(original) {
            Ok(original) => Ok(original),
            Err(original) if !original.is_normal() => Ok(Self { fields: Arc::new(ExceptionalFields {
                original: Original::Completion(original), kind: ExceptionKind::NativeBoundary }) }),
            Err(original) => Err(original),
        }
    }
    /// Borrowed same-object metadata remains protected by this exception lease.
    pub fn readout(&self) -> BorrowedException {
        match &self.fields.original {
            Original::Object(original) => original.readout(),
            Original::Completion(original) => {
                let failure = original.clone_failure();
                let readout = failure.readout;
                if let Some(release) = failure.error.destroy { unsafe { release(failure.error.payload); } }
                readout
            },
        }
    }
    /// One independently retained same Throwable/cause for the original
    /// suppression, formatter or CompletionException constructor operation.
    pub fn retained_cause(&self) -> Cause {
        match &self.fields.original {
            Original::Object(original) => original.clone().into_cause(),
            Original::Completion(original) => {
                let failure = original.clone_failure();
                Cause { context: failure.error.payload, release: failure.error.destroy,
                    describe: failure.error.describe, print_stack: failure.print_stack,
                    readout: failure.readout }
            },
        }
    }
    /// reportGet unwraps one actual CompletionException cause. Pending
    /// whenComplete delivery intentionally uses the stored exception itself.
    pub fn report_get_cause(&self) -> Self {
        match &self.fields.kind {
            ExceptionKind::Completion(cause) => cause.clone(),
            _ => self.clone(),
        }
    }
    /// Only reportGet's constructor-issued checked ExecutionException is
    /// unwrapped by AndroidFuture's ready-listener catch, never class text.
    pub fn execution_cause(&self) -> Option<Self> {
        match &self.fields.kind { ExceptionKind::Execution(cause) => Some(cause.clone()), _ => None }
    }
    /// Exact successful InterruptedException constructor used by this owner's get.
    /// A failed constructor remains its actual Error and does not acquire this fact.
    pub fn is_interrupted(&self) -> bool { matches!(self.fields.kind, ExceptionKind::Interrupted) }
    /// Exact cancellation fact supplied by this owner's cancel constructor.
    pub fn is_cancellation(&self) -> bool {
        matches!(self.fields.kind, ExceptionKind::Cancellation)
    }
    /// Original encodeThrowable: only a non-CompletionException is wrapped.
    fn completion(&self) -> Self {
        self.completion_result().unwrap_or_else(|error| error)
    }
    // AsyncSupply's catch block calls completeThrowable outside its supplier catch:
    // failure to construct CompletionException escapes run rather than completing dep.
    fn completion_result(&self) -> Result<Self, Self> {
        if matches!(self.fields.kind, ExceptionKind::Completion(_) | ExceptionKind::NativeBoundary) {
            return Ok(self.clone());
        }
        let class = "java.util.concurrent.CompletionException";
        let result = unsafe { constructor_result(
            crate::native_throwable_sdk_owner::native_runtime_exception_sdk_new_declared_cause(
                class.as_ptr(), class.len(), self.retained_cause())) };
        match result {
            Ok(original) => Ok(Self { fields: Arc::new(ExceptionalFields {
                original: Original::Object(original), kind: ExceptionKind::Completion(self.clone()) }) }),
            Err(error) => Err(Self::original(error.retained_throwable())),
        }
    }
    fn cancellation() -> Result<Self, Self> {
        let result = unsafe { constructor_result(
            crate::native_throwable_sdk_owner::cancellation_exception()) };
        result.map(|original| Self { fields: Arc::new(ExceptionalFields {
            original: Original::Object(original), kind: ExceptionKind::Cancellation }) })
            .map_err(|error| Self::original(error.retained_throwable()))
    }
}

/// The original nullable normal result or AltResult.ex. Normal null is
/// terminal, distinct from an incomplete future with no result field.
pub enum Outcome<T> {
    /// Original normal result field, including terminal null.
    Value(Option<Arc<T>>),
    /// Original AltResult.ex, retaining the same exceptional object.
    Failure(Exceptional),
}
impl<T> Clone for Outcome<T> {
    fn clone(&self) -> Self {
        match self { Self::Value(value) => Self::Value(value.clone()),
            Self::Failure(error) => Self::Failure(error.clone()) }
    }
}

/// CompletableFuture fields for the actual CompletionStage consumer. Handles
/// share one original result/stack allocation; there is no copied completion.
pub struct Stage<T> { result: CompletableFuture<Outcome<T>> }
impl<T> Clone for Stage<T> {
    fn clone(&self) -> Self { Self { result: self.result.clone() } }
}
impl<T: Send + Sync + 'static> Default for Stage<T> { fn default() -> Self { Self::new() } }
impl<T: Send + Sync + 'static> Stage<T> {
    /// Original initially incomplete future, before any dependent is enrolled.
    pub fn new() -> Self { Self { result: CompletableFuture::new() } }
    /// Normal completion preserves the same result object, including null.
    pub fn complete(&self, value: Option<Arc<T>>) -> bool {
        self.result.complete(Outcome::Value(value))
    }
    /// Public completeExceptionally stores the same original Throwable without
    /// encodeThrowable's CompletionException transformation.
    pub fn complete_exceptionally(&self, error: Exceptional) -> bool {
        self.result.complete(Outcome::Failure(error))
    }
    /// Reads the result field only, without waiting/testing interruption.
    pub fn current_result(&self) -> Option<Arc<Outcome<T>>> { self.result.current_result() }
    /// Original isDone observes any AltResult, including normal null.
    pub fn is_done(&self) -> bool { self.current_result().is_some() }
    /// Original get/reportGet over these same result/waiter fields. A real
    /// CancellationException is thrown unchanged; one CompletionException is
    /// unwrapped and then wrapped by checked ExecutionException(Throwable).
    /// Opaque native diagnoses remain explicit and never acquire Java class facts.
    pub fn get(&self) -> Result<Option<Arc<T>>, Exceptional> {
        let result = self.result.get().map_err(|error| match error {
            super::GetError::Interrupted => {
                match unsafe { constructor_result(crate::native_throwable_sdk_owner::interrupted_exception()) } {
                    Ok(original) => Exceptional { fields: Arc::new(ExceptionalFields {
                        original: Original::Object(original), kind: ExceptionKind::Interrupted }) },
                    Err(error) => Exceptional::original(error.retained_throwable()),
                }
            },
            super::GetError::Timeout => unreachable!("untimed original waitingGet"),
        })?;
        match &*result {
            Outcome::Value(value) => Ok(value.clone()),
            Outcome::Failure(error) if error.is_cancellation()
                || matches!(error.fields.kind, ExceptionKind::NativeBoundary) => Err(error.clone()),
            Outcome::Failure(error) => {
                let cause = error.report_get_cause();
                match unsafe { constructor_result(crate::native_throwable_sdk_owner::execution_exception(cause.retained_cause())) } {
                    Ok(original) => Err(Exceptional { fields: Arc::new(ExceptionalFields {
                        original: Original::Object(original), kind: ExceptionKind::Execution(cause) }) }),
                    Err(error) => Err(Exceptional::original(error.retained_throwable())),
                }
            },
        }
    }
    /// Original cancel ignores mayInterruptIfRunning; no underlying producer
    /// is interrupted. Repeated cancellation still reports true.
    pub fn cancel(&self, _may_interrupt_if_running: bool) -> Result<bool, Exceptional> {
        let changed = if self.current_result().is_none() {
            self.result.internal_complete(Outcome::Failure(Exceptional::cancellation()?))
        } else { false };
        // Original cancel invokes postComplete even if the result was already
        // normal, failed or cancelled. No producer interruption is introduced.
        self.result.post_complete();
        Ok(changed || matches!(self.current_result().as_deref(),
            Some(Outcome::Failure(error)) if error.is_cancellation()))
    }
    /// Original unipush/postComplete hook for subclass/stage implementation.
    /// No callback invocation occurs while the result/stack fields are borrowed.
    pub fn push_completion(&self, action: impl FnOnce(Arc<Outcome<T>>) + Send + 'static) {
        self.result.push_completion(action);
    }
}
impl<T: Send + Sync + 'static> Stage<T> {
    /// Original completedFuture fast result, without an executor or enrollment.
    pub fn completed(value: Option<Arc<T>>) -> Self {
        let future = Self::new();
        future.result.internal_complete(Outcome::Value(value));
        future
    }
    /// Selected direct UniCompose/UniRelay: unlike AndroidFuture's override,
    /// a relayed non-CompletionException becomes a CompletionException.
    pub fn then_compose<U: Send + Sync + 'static>(&self,
        action: impl FnOnce(Option<Arc<T>>) -> Result<Stage<U>, Exceptional> + Send + 'static)
        -> Stage<U> {
        let dependent = Stage::new();
        let result = dependent.clone();
        let source_post_fire = self.result.source_post_fire();
        self.result.push_completion_nested(move |source, mode| {
            let mut function = Some(action);
            if !result.is_done() {
                match &*source {
                    Outcome::Failure(error) => { result.result.internal_complete(Outcome::Failure(error.completion())); },
                    Outcome::Value(value) => match function.take().expect("original UniCompose.fn")(value.clone()) {
                        Err(error) => { result.result.internal_complete(Outcome::Failure(error.completion())); },
                        Ok(second) => {
                            if let Some(next) = second.current_result() {
                                result.complete_relay(&next);
                            } else {
                                let relay = result.clone();
                                let second_post_fire = second.result.source_post_fire();
                                second.result.push_completion_nested(move |next, mode| {
                                    if !relay.is_done() { relay.complete_relay(&next); }
                                    second_post_fire(mode);
                                    relay.result.post_fire(mode)
                                });
                            }
                        },
                    },
                }
            }
            drop(function); // original fn=null before postFire, including a done dependent
            source_post_fire(mode);
            result.result.post_fire(mode)
        });
        dependent
    }
    fn complete_relay(&self, next: &Outcome<T>) {
        self.result.internal_complete(match next {
            Outcome::Value(value) => Outcome::Value(value.clone()),
            Outcome::Failure(error) => Outcome::Failure(error.completion()),
        });
    }
    /// Original direct UniHandle receives the stored Throwable (not reportGet's
    /// unwrapped cause), may recover normally, and wraps a handler's own throw.
    pub fn handle<U: Send + Sync + 'static>(&self,
        action: impl FnOnce(Outcome<T>) -> Result<Option<Arc<U>>, Exceptional> + Send + 'static)
        -> Stage<U> {
        let dependent = Stage::new();
        let result = dependent.clone();
        let source_post_fire = self.result.source_post_fire();
        self.result.push_completion_nested(move |source, mode| {
            let mut function = Some(action);
            if !result.is_done() {
                result.result.internal_complete(match function.take().expect("original UniHandle.fn")((*source).clone()) {
                    Ok(value) => Outcome::Value(value),
                    Err(error) => Outcome::Failure(error.completion()),
                });
            }
            drop(function);
            source_post_fire(mode);
            result.result.post_fire(mode)
        });
        dependent
    }
    /// Original direct UniExceptionally only invokes its function for a stored
    /// exceptional result. A normal result is relayed with the same identity.
    pub fn exceptionally(&self,
        action: impl FnOnce(Exceptional) -> Result<Option<Arc<T>>, Exceptional> + Send + 'static)
        -> Stage<T> {
        let dependent = Stage::new();
        let result = dependent.clone();
        let source_post_fire = self.result.source_post_fire();
        self.result.push_completion_nested(move |source, mode| {
            let mut function = Some(action);
            if !result.is_done() {
                result.result.internal_complete(match &*source {
                    Outcome::Value(value) => Outcome::Value(value.clone()),
                    Outcome::Failure(error) => match function.take().expect("original UniExceptionally.fn")(error.clone()) {
                        Ok(value) => Outcome::Value(value),
                        Err(error) => Outcome::Failure(error.completion()),
                    },
                });
            }
            drop(function);
            source_post_fire(mode);
            result.result.post_fire(mode)
        });
        dependent
    }
    /// Inherited CompletableFuture.thenAccept: source failures and action
    /// failures encode an actual CompletionException; actions run inline on
    /// their completing/registering thread. The returned future is independent.
    pub fn then_accept(&self,
        action: impl FnOnce(Option<Arc<T>>) -> Result<(), Exceptional> + Send + 'static) -> Stage<()> {
        let dependent = Stage::new();
        let result = dependent.clone();
        let source_post_fire = self.result.source_post_fire();
        self.result.push_completion_nested(move |source, mode| {
            let mut function = Some(action);
            if !result.is_done() {
                result.result.internal_complete(match &*source {
                    Outcome::Failure(error) => Outcome::Failure(error.completion()),
                    Outcome::Value(value) => match function.take().expect("original UniAccept.fn")(value.clone()) {
                        Ok(()) => Outcome::Value(None),
                        Err(error) => Outcome::Failure(error.completion()),
                    },
                });
            }
            drop(function);
            source_post_fire(mode);
            result.result.post_fire(mode)
        });
        dependent
    }
}

/// Original CompletableFuture.AsyncSupply. Its dep/fn references are retired at the
/// beginning of run; the same future's result CAS and completion stack remain authoritative.
pub struct AsyncSupply<T, F> { fields: std::sync::Mutex<Option<(Stage<T>, F)>> }
impl<T: Send + Sync + 'static, F: FnOnce() -> Result<Option<Arc<T>>, Exceptional>> AsyncSupply<T, F> {
    /// The caller submits this actual AsyncSupply to its original Executor. A rejected
    /// execute does not run or complete the future and leaves release to the submitted root.
    pub fn new(dependent: Stage<T>, supplier: F) -> Self {
        Self { fields: std::sync::Mutex::new(Some((dependent, supplier))) }
    }
    /// Original AsyncSupply.run: only the first invocation clears/uses dep/fn. A completed
    /// or cancelled dep skips the supplier, and a completion race keeps its original winner.
    pub fn run(&self) -> Result<(), Exceptional> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        let Some((dependent, supplier)) = fields else { return Ok(()); };
        if dependent.current_result().is_none() {
            let outcome = match supplier() {
                Ok(value) => Outcome::Value(value),
                Err(error) => Outcome::Failure(error.completion_result()?),
            };
            dependent.result.internal_complete(outcome);
        }
        dependent.result.post_complete();
        Ok(())
    }
}
