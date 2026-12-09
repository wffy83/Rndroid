// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/infra/AndroidFuture.java
// Copyright (C) 2019 The Android Open Source Project

//! AndroidFuture's selected constructor/completion/Direct thenCompose path.
//! The superclass is the original CoreOj CompletableFuture; own listeners are
//! FIFO and run after its inherited completion stack. No new scheduler exists.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_completable_future::stage::{Exceptional, Outcome, Stage};
use native_handler_runtime::{CallbackFailure, Handler, ObjectToken};
use std::{fmt::Display, sync::{Arc, Mutex, MutexGuard, Weak}};

type Result<T> = std::result::Result<T, CallbackFailure>;
type Listener<T> = dyn Fn(Outcome<T>) -> Result<()> + Send + Sync;
type Outer = dyn Send + Sync;
fn lock<T>(fields: &Mutex<T>) -> MutexGuard<'_, T> {
    fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
struct Fields<T> {
    superclass: Stage<T>,
    timeout_handler: Handler,
    token: ObjectToken,
    listeners: Mutex<Vec<Arc<Listener<T>>>>,
    // Lifetime-only facet of a bound consumer, not Future business state. Its
    // outward handle owns the same bound object; resident mInFlightSessions
    // stores an inward handle and cannot form User -> Future -> User rings.
    outer: Option<Weak<Outer>>,
    // Only ThenComposeAsync populates its actual subclass fields. The base
    // constructor has no such state; they live until the same subclass object.
    _subclass_fields: Mutex<Option<Arc<dyn Send + Sync>>>,
}
struct ThenComposeFields<T, F> {
    source_result: Mutex<Option<Option<Arc<T>>>>,
    function: Mutex<Option<Arc<F>>>,
}
struct ClearFunction<'a, F>(&'a Mutex<Option<Arc<F>>>);
impl<F> Drop for ClearFunction<'_, F> {
    fn drop(&mut self) { lock(self.0).take(); }
}

/// One original AndroidFuture object, with inward vs escaping consumer leases.
pub struct AndroidFuture<T> { fields: Arc<Fields<T>>, outer: Option<Arc<Outer>> }
impl<T> Clone for AndroidFuture<T> {
    fn clone(&self) -> Self { Self { fields: Arc::clone(&self.fields), outer: self.outer.clone() } }
}
impl<T: Send + Sync + Display + 'static> AndroidFuture<T> {
    /// Original super(), mLock, DIRECT listener executor and shared default
    /// timeout Handler initialization. The new() constructor's remote origin
    /// is null; Parcel/IPC constructors have no selected consumer here.
    pub fn new() -> Result<Self> { Self::construct(None) }
    /// Same constructor with the native bound-object lifetime facet. This is
    /// not an added Android field/API or a second future/consumer allocation.
    pub fn new_with_outer(outer: Arc<Outer>) -> Result<Self> { Self::construct(Some(outer)) }
    fn construct(outer: Option<Arc<Outer>>) -> Result<Self> {
        let superclass = Stage::new();
        let listeners = Mutex::new(Vec::new());
        let timeout_handler = super::get_main_handler()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Self { fields: Arc::new(Fields { superclass, timeout_handler,
            token: ObjectToken::new(), listeners, outer: outer.as_ref().map(Arc::downgrade),
            _subclass_fields: Mutex::new(None) }), outer })
    }
    /// Resident reference to the same object, excluding an enclosing-object
    /// root. External callbacks/tasks must retain outward_reference instead.
    pub fn inward_reference(&self) -> Self {
        Self { fields: Arc::clone(&self.fields), outer: None }
    }
    /// An escaping use retains the actual same enclosing consumer until its
    /// last queued callback/registration lease is released.
    pub fn outward_reference(&self) -> Result<Self> {
        let outer = match &self.fields.outer {
            None => None,
            Some(outer) => Some(outer.upgrade().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::InvalidData,
                    "NativeBoundary: AndroidFuture lost its original bound consumer")))?),
        };
        Ok(Self { fields: Arc::clone(&self.fields), outer })
    }
    /// The exact same original Future identity across inward/outward handles.
    pub fn same_object(&self, other: &Self) -> bool { Arc::ptr_eq(&self.fields, &other.fields) }
    /// Original isDone, including a normal-null or exceptional result.
    pub fn is_done(&self) -> bool { self.fields.superclass.is_done() }
    /// Original inherited get, including checked ExecutionException and actual
    /// Interrupted/Cancellation failures from the same superclass owner.
    pub fn get(&self) -> Result<Option<Arc<T>>> { self.fields.superclass.get().map_err(failure) }
    /// Original complete: superclass dependent stack first, then onCompleted.
    pub fn complete(&self, value: Option<Arc<T>>) -> Result<bool> {
        let completed = self.fields.superclass.complete(value);
        if completed { self.on_completed(false)?; }
        Ok(completed)
    }
    /// Stores the original exception unchanged; superclass dependents may wrap
    /// it, while AndroidFuture's own pending listeners receive that exact ex.
    pub fn complete_exceptionally(&self, error: Exceptional) -> Result<bool> {
        let completed = self.fields.superclass.complete_exceptionally(error);
        if completed { self.on_completed(false)?; }
        Ok(completed)
    }
    /// Original CF cancel does not interrupt its producer. Even an already
    /// cancelled result reports true and repeats Android onCompleted/timeout
    /// removal, as the actual override does after super.cancel.
    pub fn cancel(&self, may_interrupt_if_running: bool) -> Result<bool> {
        let changed = self.fields.superclass.cancel(may_interrupt_if_running).map_err(failure)?;
        if changed { self.on_completed(true)?; }
        Ok(changed)
    }
    fn cancel_timeout(&self) -> Result<()> {
        self.fields.timeout_handler.remove_callbacks_and_messages(Some(self.fields.token))
            .map(|_| ()).map_err(CallbackFailure::new)
    }
    fn on_completed(&self, report_get: bool) -> Result<()> {
        let _root = self.outward_reference()?;
        self.cancel_timeout()?;
        let listeners = std::mem::take(&mut *lock(&self.fields.listeners));
        let result = self.fields.superclass.current_result().expect("original completed result");
        let result = if report_get { self.report_get() } else { (*result).clone() };
        // Original composed mListener invokes oldListener before action. It
        // catches/logs each actual Throwable independently and continues.
        for listener in listeners { call_listener(&listener, result.clone())?; }
        Ok(())
    }
    /// Selected original whenComplete/DIRECT_EXECUTOR. Different-executor
    /// registration/Parcel origin/timeout API have no reached consumer here.
    pub fn when_complete(&self, listener: Arc<Listener<T>>) -> Result<()> {
        let ready = {
            let mut listeners = lock(&self.fields.listeners);
            if !self.is_done() { listeners.push(Arc::clone(&listener)); false } else { true }
        };
        if ready {
            let _root = self.outward_reference()?;
            // Original ready path calls get(): one CompletionException cause
            // is unwrapped before its ExecutionException is caught here.
            call_listener(&listener, self.report_get())?;
        }
        Ok(())
    }
    /// Actual AndroidFuture.ThenComposeAsync with DIRECT_EXECUTOR. Its source
    /// enrollment and second-job callback retain the same dependent object;
    /// no CompletionException is introduced by the subclass.
    pub fn then_compose<U: Send + Sync + Display + 'static>(&self,
        function: impl Fn(Option<Arc<T>>) -> Result<AndroidFuture<U>> + Send + Sync + 'static)
        -> Result<AndroidFuture<U>> {
        let root = self.outward_reference()?;
        let dependent = AndroidFuture::construct(root.outer.clone())?;
        let inward = dependent.inward_reference();
        let subclass = Arc::new(ThenComposeFields { source_result: Mutex::new(None::<Option<Arc<T>>>),
            function: Mutex::new(Some(Arc::new(function))) });
        *lock(&dependent.fields._subclass_fields) = Some(subclass.clone());
        // Same mSourceResult retains the first result even after mFn clears.
        self.when_complete(Arc::new(move |source| {
            let dependent = inward.outward_reference()?;
            match source {
                Outcome::Failure(error) => { dependent.complete_exceptionally(error)?; },
                Outcome::Value(value) => {
                    *lock(&subclass.source_result) = Some(value.clone());
                    let function = lock(&subclass.function).clone().ok_or_else(|| CallbackFailure::new(
                        std::io::Error::new(std::io::ErrorKind::InvalidData,
                            "NativeBoundary: ThenCompose function invoked after original mFn cleared")))?;
                    // Original mFn remains the same object throughout apply
                    // and catch/completeExceptionally. Its finally clears it
                    // before the second job is enrolled, including opaque errors.
                    let clear_function = ClearFunction(&subclass.function);
                    let second = match function(value) {
                        Ok(second) => second,
                        Err(error) => {
                            let original = exceptional(&error)?;
                            dependent.complete_exceptionally(original)?;
                            return Ok(());
                        },
                    };
                    drop(clear_function);
                    drop(function);
                    let next = dependent.inward_reference();
                    // second's operation owns its outward root; on each call
                    // acquire that same dependent's outward bound-consumer lease.
                    second.when_complete(Arc::new(move |result| {
                        let dependent = next.outward_reference()?;
                        match result {
                            Outcome::Value(value) => { dependent.complete(value)?; },
                            Outcome::Failure(error) => { dependent.complete_exceptionally(error)?; },
                        }
                        Ok(())
                    }))?;
                },
            }
            Ok(())
        }))?;
        Ok(dependent)
    }
    /// Inherited CF.thenAccept uses its superclass stack, not mListener. It
    /// fires before this AndroidFuture's onCompleted and returns an ordinary
    /// CF result, whose exceptional completion remains real even if ignored.
    pub fn then_accept(&self,
        action: impl FnOnce(Option<Arc<T>>) -> std::result::Result<(), Exceptional> + Send + 'static)
        -> Stage<()> { self.fields.superclass.then_accept(action) }
    fn report_get(&self) -> Outcome<T> {
        match self.fields.superclass.get() {
            Ok(value) => Outcome::Value(value),
            Err(error) => Outcome::Failure(error.execution_cause().unwrap_or(error)),
        }
    }
}
/// Converts only actual Throwable producer metadata. The original CallbackFailure
/// remains returned unchanged for an opaque Native error, never false success.
pub fn exceptional(error: &CallbackFailure) -> Result<Exceptional> {
    Exceptional::from_completion(error.clone().into_future_completion()).map_err(|_| error.clone())
}
/// Projects the same original exception to Framework dispatch, preserving its
/// identity, readout, cause/suppression and supplying-code lifetime.
pub fn failure(error: Exceptional) -> CallbackFailure {
    let cause = error.retained_cause();
    unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload: cause.context,
            destroy: cause.release, describe: cause.describe },
        thread_death: cause.readout.operations.thread_death,
        print_stack: cause.print_stack, readout: cause.readout,
    }) }
}
fn call_listener<T: Display>(listener: &Arc<Listener<T>>, result: Outcome<T>) -> Result<()> {
    let first = match listener(result.clone()) { Ok(()) => return Ok(()), Err(error) => error };
    let _original = exceptional(&first)?;
    let error = match &result {
        Outcome::Value(_) => match listener(Outcome::Failure(exceptional(&first)?)) {
            Ok(()) => return Ok(()), Err(error) => { let _ = exceptional(&error)?; error },
        },
        Outcome::Failure(original) => {
            unsafe { native_throwable_sdk::add_suppressed(
                native_throwable_sdk::borrowed_readout(&first).ok_or_else(|| first.clone())?,
                original.retained_cause())?; }
            first
        },
    };
    let value = match result { Outcome::Value(Some(value)) => value.to_string(),
        _ => "null".into() };
    let message = format!("Failed to call whenComplete listener. res = {value}");
    unsafe { crate::native_log_output::write_exception_utf16(0, 6,
        &"AndroidFuture".to_utf16_vec(),
        &message.to_utf16_vec(),
        native_throwable_sdk::borrowed_readout(&error).ok_or_else(|| error.clone())?)
        .map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure) }
}
