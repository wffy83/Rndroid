// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Original FutureTask's references to producer-owned values/exceptions and its done hook.
#![allow(missing_docs)]
use std::ffi::c_void;
/// Internal Rust Callable in the same shared FutureTask; not a new C callback or API slot.
pub trait RustCallable: Send + Sync {
    /// # Safety
    /// thread is retained current Thread identity; call does not unwind across Runtime.
    unsafe fn call(&self, thread: *const c_void) -> Completion;
}
pub use native_thread_abi::{Failure, Run, UncaughtFailure};
pub type Retain = unsafe extern "C" fn(*mut c_void);
/// One nullable, immutable producer-owned object reference. Retain/release are infallible
/// lifetime operations, not user callbacks; they cannot unwind or reenter FutureTask.
#[repr(C)]
pub struct Value {
    context: *mut c_void,
    retain: Option<Retain>,
    release: Option<Retain>,
}
unsafe impl Send for Value {}
unsafe impl Sync for Value {}
impl Value {
    pub const fn null() -> Self { Self { context: std::ptr::null_mut(), retain: None, release: None } }
    /// # Safety
    /// Transfers one immutable Send+Sync reference; operations must obey the lifetime-only
    /// contract above and act on this same identity until its last reference is released.
    pub unsafe fn from_owned(context: *mut c_void, retain: Retain, release: Retain) -> Self {
        Self { context, retain: Some(retain), release: Some(release) }
    }
    /// Keeps the same producer-owned value through the existing Future result lease.
    pub fn from_arc<T: Send + Sync + 'static>(value: std::sync::Arc<T>) -> Self {
        // API: M:java.util.concurrent.FutureTask#get()
        unsafe extern "C" fn retain<T>(value: *mut c_void) {
            std::sync::Arc::increment_strong_count(value.cast::<T>());
        }
        // API: M:java.util.concurrent.FutureTask#get()
        unsafe extern "C" fn release<T>(value: *mut c_void) {
            std::sync::Arc::decrement_strong_count(value.cast::<T>());
        }
        // The thread-safe Arc can be retained and released by any Future consumer.
        unsafe { Self::from_owned(std::sync::Arc::into_raw(value).cast_mut().cast(),
            retain::<T>, release::<T>) }
    }
    pub fn as_ptr(&self) -> *mut c_void { self.context }
}
impl Clone for Value {
    fn clone(&self) -> Self {
        if !self.context.is_null() { unsafe { self.retain.expect("object retain")(self.context); } }
        Self { context: self.context, retain: self.retain, release: self.release }
    }
}
impl Drop for Value {
    fn drop(&mut self) {
        if !self.context.is_null() { unsafe { self.release.expect("object release")(self.context); } }
    }
}
/// Native terminal report: failure is the original cause of ExecutionException, not a
/// replacement Throwable. The admitted done().get() consumer only inspects that cause.
#[repr(C)]
pub struct Completion {
    pub value: Value,
    failure: UncaughtFailure,
    retain_failure: Option<Retain>,
    cancelled: bool,
}
unsafe impl Send for Completion {}
unsafe impl Sync for Completion {}
impl Completion {
    pub fn normal(value: Value) -> Self {
        Self { value, failure: UncaughtFailure::success(), retain_failure: None, cancelled: false }
    }
    /// # Safety
    /// Transfers an original non-null exception reference. Retain must preserve its identity
    /// and all diagnostics, and obey the same immutable/lifetime-only contract as Value.
    pub unsafe fn exceptional(failure: UncaughtFailure, retain: Retain) -> Self {
        assert!(!failure.error.payload.is_null());
        Self { value: Value::null(), failure, retain_failure: Some(retain), cancelled: false }
    }
    /// State-only report for done().get()'s CancellationException branch. Cancellation
    /// itself does not construct that Throwable; each actual get does so at its own call.
    pub fn cancelled() -> Self {
        Self { value: Value::null(), failure: UncaughtFailure::success(),
            retain_failure: None, cancelled: true }
    }
    pub fn is_cancelled(&self) -> bool { self.cancelled }
    pub fn is_normal(&self) -> bool { self.failure.error.payload.is_null() }
    pub fn clone_failure(&self) -> UncaughtFailure {
        if self.is_normal() { return UncaughtFailure::success(); }
        unsafe { self.retain_failure.expect("exception retain")(self.failure.error.payload); }
        UncaughtFailure { error: Failure { payload: self.failure.error.payload,
            destroy: self.failure.error.destroy, describe: self.failure.error.describe },
            thread_death: self.failure.thread_death, print_stack: self.failure.print_stack,
            readout: self.failure.readout }
    }
}
impl Clone for Completion {
    fn clone(&self) -> Self {
        Self { value: self.value.clone(), failure: self.clone_failure(),
            retain_failure: self.retain_failure, cancelled: self.cancelled }
    }
}
impl Drop for Completion {
    fn drop(&mut self) {
        if !self.is_normal() { unsafe {
            self.failure.error.destroy.expect("exception release")(self.failure.error.payload);
        } }
    }
}
#[repr(C)]
pub struct Callable {
    pub context: *mut c_void,
    pub invoke: unsafe extern "C" fn(*mut c_void, *const c_void) -> Completion,
    pub release: Retain,
}
/// Original Runnable invocation: a normal completion carries no return value; an exceptional
/// completion owns the thrown reference and its retain operation for FutureTask.setException.
#[repr(C)]
pub struct Runnable {
    pub context: *mut c_void,
    pub invoke: unsafe extern "C" fn(*mut c_void, *const c_void) -> Completion,
    pub release: Retain,
}
#[repr(C)]
pub struct Done {
    pub context: *mut c_void,
    pub invoke: unsafe extern "C" fn(*mut c_void, *const Completion) -> UncaughtFailure,
    pub release: Retain,
}
/// Original untimed get result. Exceptional variants transfer a newly constructed exception,
/// not the stored cause; repeated get calls construct independent wrappers around that cause.
#[repr(C)]
pub enum GetOutcome {
    Completed(Value), Interrupted(UncaughtFailure), Execution(UncaughtFailure),
    Cancelled(UncaughtFailure),
    /// Actual failure of the report Throwable's constructor, not that target exception.
    ConstructionFailure(UncaughtFailure),
}
/// The original TimeUnit argument's finite unit, without a Java enum object or identity.
/// A null pointer to this value at get_timed is the original null-unit argument.
#[repr(i32)]
#[derive(Clone, Copy)]
pub enum TimeUnit {
    Nanoseconds, Microseconds, Milliseconds, Seconds, Minutes, Hours, Days,
}
impl TimeUnit {
    /// Original TimeUnit.toNanos signed-long saturation; no clock is read here.
    pub fn to_nanos(self, duration: i64) -> i64 {
        let scale = match self {
            Self::Nanoseconds => 1, Self::Microseconds => 1_000,
            Self::Milliseconds => 1_000_000, Self::Seconds => 1_000_000_000,
            Self::Minutes => 60_000_000_000, Self::Hours => 3_600_000_000_000,
            Self::Days => 86_400_000_000_000,
        };
        duration.saturating_mul(scale)
    }
}
/// Timed get's separate API result. The existing untimed GetOutcome layout and
/// all of its readers remain unchanged. Each error transfers one original Throwable.
#[repr(C)]
pub enum TimedGetOutcome {
    Reported(GetOutcome), Timeout(UncaughtFailure), NullUnit(UncaughtFailure),
}
#[repr(C)]
pub enum CancelOutcome { NotCancelled, Cancelled, Thrown(UncaughtFailure) }
/// An owning reference issued by the original FutureTask provider.
#[repr(transparent)]
#[derive(Clone)]
pub struct OwnedFuture(native_application_abi::SharedReference);
impl OwnedFuture {
    /// # Safety
    /// The reference owns an actual FutureTask and its allocator's lifetime operations.
    pub unsafe fn from_owner(reference: native_application_abi::SharedReference) -> Self {
        Self(reference)
    }
    pub fn as_ptr(&self) -> *const c_void { self.0.as_ptr() }
    pub fn reference(&self) -> &native_application_abi::Reference { self.0.as_reference() }
}
extern "C" {
    pub fn native_future_task_create(callable: Callable, done: Done) -> OwnedFuture;
    pub fn native_future_task_create_runnable(runnable: Runnable, result: Value,
        source: *const native_application_abi::Reference) -> OwnedFuture;
    pub fn native_future_task_get(task: *const c_void) -> GetOutcome;
    pub fn native_future_task_get_timed(task: *const c_void, timeout: i64,
        unit: *const TimeUnit) -> TimedGetOutcome;
    pub fn native_future_task_run(task: *const c_void, thread: *const c_void) -> UncaughtFailure;
    pub fn native_future_task_cancel_without_interrupt(task: *const c_void) -> CancelOutcome;
    pub fn native_future_task_to_string(task: *const c_void, out: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void;
}
