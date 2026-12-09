// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! FutureTask.java run/set/setException/finishCompletion and untimed/timed awaitDone.
//! cancel(false) is paired with the worker's actual delayed Future consumer. Interrupting
//! cancellation and runAndReset are not exposed by the reached paths.
#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

#[cfg(not(native_framework_libcore))]
extern crate self as native_future_task;
#[cfg(not(native_framework_libcore))]
extern crate native_java_lang_object;
#[cfg(not(native_framework_libcore))]
extern crate native_throwable_sdk_owner;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub use native_future_task_abi::{Callable, Completion, Done, TimeUnit, UncaughtFailure, Value};
use native_future_task_abi::{CancelOutcome, GetOutcome, OwnedFuture, TimedGetOutcome};
mod get_error;
pub use get_error::GetError;
use native_thread_client::Thread;
use std::{ffi::c_void, sync::{Arc, Mutex, atomic::{AtomicI32, AtomicPtr, Ordering}}};
const NEW: i32 = 0;
const COMPLETING: i32 = 1;
const NORMAL: i32 = 2;
const EXCEPTIONAL: i32 = 3;
const CANCELLED: i32 = 4;
mod report;
mod executors;
enum Body { Sdk(Callable), Rust(Arc<dyn native_future_task_abi::RustCallable>) }
unsafe impl Send for Body {}
unsafe impl Sync for Body {}
impl Body {
    unsafe fn call(&self, thread: *const c_void) -> Completion { match self {
        Self::Sdk(body) => (body.invoke)(body.context, thread),
        Self::Rust(body) => body.call(thread),
    } }
}
impl Drop for Body { fn drop(&mut self) { if let Self::Sdk(body) = self {
    unsafe { (body.release)(body.context); }
} } }
struct Task {
    // Object's lazy identity hash belongs to this allocation, not a client or
    // pool queue wrapper. It is not an equality token or an address hash.
    identity_hash: AtomicI32,
    state: AtomicI32,
    runner: AtomicPtr<c_void>,
    callable: Mutex<Option<Arc<Body>>>,
    outcome: Mutex<Option<Completion>>,
    // Same LIFO waiter order as FutureTask's Treiber stack; no foreign call under this lock.
    waiters: Mutex<Vec<Arc<Waiter>>>,
    done: Option<Done>,
}
struct Waiter { thread: Mutex<Option<Thread>> }
enum AwaitDone { State(i32), Interrupted(report::Constructed) }
impl Task {
    fn remove_waiter(&self, waiter: &Arc<Waiter>) {
        let thread = waiter.thread.lock().unwrap().take();
        self.waiters.lock().unwrap().retain(|entry| !Arc::ptr_eq(entry, waiter));
        drop(thread);
    }
    fn finish_waiters(&self) {
        let waiters = std::mem::take(&mut *self.waiters.lock().unwrap());
        for waiter in waiters.into_iter().rev() {
            let thread = waiter.thread.lock().unwrap().take();
            if let Some(thread) = thread { thread.unpark(); }
        }
    }
    fn report(&self, state: i32) -> GetOutcome {
        if state >= CANCELLED {
            return unsafe { report::cancelled() }.into_get(GetOutcome::Cancelled);
        }
        let outcome = self.outcome.lock().unwrap().as_ref()
            .expect("terminal FutureTask outcome").clone();
        // Throwable construction occurs after the outcome storage guard ends.
        if outcome.is_normal() { GetOutcome::Completed(outcome.value.clone()) }
        else { unsafe { report::execution(outcome.clone_failure()) }.into_get(GetOutcome::Execution) }
    }
    fn get(&self) -> GetOutcome {
        let state = self.state.load(Ordering::SeqCst);
        if state > COMPLETING { return self.report(state); }
        match self.await_done(false, 0) {
            AwaitDone::State(state) => self.report(state),
            AwaitDone::Interrupted(failure) => failure.into_get(GetOutcome::Interrupted),
        }
    }
    fn await_done(&self, timed: bool, nanos: i64) -> AwaitDone {
        let mut start_time = 0;
        let mut waiter: Option<Arc<Waiter>> = None;
        let mut queued = false;
        loop {
            let state = self.state.load(Ordering::SeqCst);
            if state > COMPLETING {
                // Original awaitDone only clears q.thread here. finishCompletion
                // owns the stack unlink; timeout/interruption use removeWaiter.
                if let Some(waiter) = &waiter {
                    let thread = waiter.thread.lock().unwrap().take();
                    drop(thread);
                }
                return AwaitDone::State(state);
            } else if state == COMPLETING {
                native_thread_client::yield_current();
            } else if native_thread_client::interrupted() {
                if let Some(waiter) = &waiter { self.remove_waiter(waiter); }
                return AwaitDone::Interrupted(unsafe { report::interrupted() });
            } else if waiter.is_none() {
                // No Thread.current, waiter allocation or nanoTime for nonpositive
                // timeouts; interruption above still has its original precedence.
                if timed && nanos <= 0 { return AwaitDone::State(state); }
                waiter = Some(Arc::new(Waiter { thread: Mutex::new(Some(Thread::current())) }));
            } else if !queued {
                self.waiters.lock().unwrap().push(waiter.as_ref().unwrap().clone());
                queued = true;
            } else if timed {
                let park_nanos = if start_time == 0 {
                    start_time = native_system_time::nano_time();
                    if start_time == 0 { start_time = 1; }
                    nanos
                } else {
                    let elapsed = native_system_time::nano_time().wrapping_sub(start_time);
                    if elapsed >= nanos {
                        self.remove_waiter(waiter.as_ref().unwrap());
                        return AwaitDone::State(self.state.load(Ordering::SeqCst));
                    }
                    nanos.wrapping_sub(elapsed)
                };
                // Exactly one nanoTime per timed park attempt, with the original
                // recheck after that potentially slow operation; no guard spans park.
                if self.state.load(Ordering::SeqCst) < COMPLETING {
                    native_thread_client::park_nanos(self as *const Self as u64, park_nanos);
                }
            } else {
                native_thread_client::park(self as *const Self as u64);
            }
        }
    }

}
unsafe impl Send for Task {}
unsafe impl Sync for Task {}
impl Task {
    unsafe fn done(&self, report: &Completion) -> UncaughtFailure {
        self.done.as_ref().map_or_else(UncaughtFailure::success,
            |done| (done.invoke)(done.context, report))
    }
}
impl Drop for Task { fn drop(&mut self) { if let Some(done) = &self.done {
    unsafe { (done.release)(done.context); }
} } }
struct Runner<'a>(&'a AtomicPtr<c_void>);
impl Drop for Runner<'_> { fn drop(&mut self) { self.0.store(std::ptr::null_mut(), Ordering::SeqCst); } }
/// A retained reference to the original FutureTask state.
#[derive(Clone)]
pub struct FutureTask(Arc<Task>);

impl FutureTask {
    /// # Safety
    /// Callable and done transfer ownership and obey their callback lifetime contract.
    pub unsafe fn new(callable: Callable, done: Done) -> Self {
        Self::create(Body::Sdk(callable), Some(done))
    }

    /// Original construction from a Rust-owned Callable with the empty base done hook.
    pub fn from_callable(callable: Arc<dyn native_future_task_abi::RustCallable>) -> Self {
        Self::create(Body::Rust(callable), None)
    }

    fn create(callable: Body, done: Option<Done>) -> Self {
        Self(Arc::new(Task { identity_hash: AtomicI32::new(0),
            state: AtomicI32::new(NEW), runner: AtomicPtr::new(std::ptr::null_mut()),
            callable: Mutex::new(Some(Arc::new(callable))), outcome: Mutex::new(None),
            waiters: Mutex::new(Vec::new()), done }))
    }

    pub(crate) fn into_owned(self) -> OwnedFuture {
        let object = Arc::into_raw(self.0).cast();
        unsafe {
            let reference = native_application_abi::Reference::from_raw_parts(
                object, retain_task, release_task);
            OwnedFuture::from_owner(native_application_abi::SharedReference::from_owned(reference))
        }
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn get_outcome(&self) -> GetOutcome { self.0.get() }

    pub fn get(&self) -> Result<Value, GetError> {
        get_error::get_result(self.0.get())
    }

    pub fn get_timeout(&self, timeout: i64, unit: Option<TimeUnit>) -> Result<Value, GetError> {
        get_error::timed_result(self.0.get_timed(timeout, unit))
    }

    pub fn get_timeout_millis(&self, timeout: i64) -> Result<Value, GetError> {
        self.get_timeout(timeout, Some(TimeUnit::Milliseconds))
    }

    /// # Safety
    /// Thread is the retained current Thread identity.
    pub unsafe fn run(&self, thread: *const c_void) -> UncaughtFailure {
        self.0.run(thread)
    }

    pub fn cancel_without_interrupt(&self) -> Result<bool, UncaughtFailure> {
        match self.0.cancel_without_interrupt() {
            CancelOutcome::NotCancelled => Ok(false),
            CancelOutcome::Cancelled => Ok(true),
            CancelOutcome::Thrown(failure) => Err(failure),
        }
    }

    pub fn object_to_string(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        self.0.object_to_string()
    }
}

/// Constructor used by the SDK Callable boundary.
// API: C:java.util.concurrent.FutureTask#<init>(java.util.concurrent.Callable<V>)
#[no_mangle]
pub unsafe extern "C" fn native_future_task_create(callable: Callable, done: Done) -> OwnedFuture {
    FutureTask::new(callable, done).into_owned()
}

#[cfg(not(native_framework_libcore))]
pub fn create_rust(callable: Arc<dyn native_future_task_abi::RustCallable>) -> OwnedFuture {
    FutureTask::from_callable(callable).into_owned()
}

impl Task {
    /// Original concrete FutureTask.toString, including Android 14's deliberate
    /// omission of Callable.toString for nonterminal tasks (b/241297967).
    fn object_to_string(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        let status = match self.state.load(Ordering::SeqCst) {
            NORMAL => "[Completed normally]".to_utf16_vec(),
            EXCEPTIONAL => {
                // No storage lock spans the original Throwable's virtual formatter.
                let outcome = self.outcome.lock().unwrap().as_ref().expect("published outcome").clone();
                let error = unsafe { native_handler_runtime::CallbackFailure::from_uncaught(outcome.clone_failure()) };
                let mut text = "[Completed exceptionally: ".to_utf16_vec();
                text.extend(native_throwable_sdk::callback_failure_to_string(&error)?);
                text.push(u16::from(b']')); text
            },
            CANCELLED | 5 | 6 => "[Cancelled]".to_utf16_vec(),
            _ => "[Not completed]".to_utf16_vec(),
        };
        // super.toString is evaluated AFTER the status expression, as in AOSP.
        let mut value = crate::native_java_lang_object::default_to_string("java.util.concurrent.FutureTask",
            crate::native_java_lang_object::identity_hash_code(&self.identity_hash))
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        value.extend(status); Ok(value)
    }
}

#[cfg(not(native_framework_libcore))]
pub unsafe fn object_to_string(task: *const c_void)
    -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
    (*task.cast::<Task>()).object_to_string()
}

/// Original public Object.toString override on the same concrete FutureTask.
/// # Safety
/// The receiver remains retained; emit borrows text only for the synchronous call.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_future_task_to_string(task: *const c_void, out: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void {
    match (*task.cast::<Task>()).object_to_string() {
        Ok(text) => { emit(out, text.as_ptr(), text.len()); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}
/// # Safety
/// Task is a live owned reference; adds one independent reference for submission or waiting.
// API: C:java.util.concurrent.FutureTask#<init>(Runnable,V)
unsafe extern "C" fn retain_task(task: *const c_void) {
    Arc::increment_strong_count(task.cast::<Task>());
}
/// # Safety
/// Task stays retained until return; caller is attached to the original shared Thread runtime.
// API: M:java.util.concurrent.FutureTask#get()
#[no_mangle]
pub unsafe extern "C" fn native_future_task_get(task: *const c_void) -> GetOutcome {
    (*task.cast::<Task>()).get()
}
// API: M:java.util.concurrent.FutureTask#get(long,java.util.concurrent.TimeUnit)
/// Original timed get, including null TimeUnit before even a terminal-state read.
/// # Safety
/// Task is retained until return and the current Thread is attached to the shared runtime.
/// A non-null unit points to one valid TimeUnit value, borrowed throughout this call.
#[no_mangle]
pub unsafe extern "C" fn native_future_task_get_timed(task: *const c_void, timeout: i64,
    unit: *const TimeUnit) -> TimedGetOutcome {
    (*task.cast::<Task>()).get_timed(timeout, unit.as_ref().copied())
}

impl Task {
    fn get_timed(&self, timeout: i64, unit: Option<TimeUnit>) -> TimedGetOutcome {
        let Some(unit) = unit else {
            return unsafe { report::null_unit() }.into_timed(TimedGetOutcome::NullUnit);
        };
        let state = self.state.load(Ordering::SeqCst);
        let state = if state <= COMPLETING {
            match self.await_done(true, unit.to_nanos(timeout)) {
                AwaitDone::State(state) if state <= COMPLETING =>
                    return unsafe { report::timeout() }.into_timed(TimedGetOutcome::Timeout),
                AwaitDone::State(state) => state,
                AwaitDone::Interrupted(failure) =>
                    return TimedGetOutcome::Reported(failure.into_get(GetOutcome::Interrupted)),
            }
        } else { state };
        TimedGetOutcome::Reported(self.report(state))
    }
}

/// # Safety
/// Consumes one live task reference, with no outstanding borrow using that same reference.
// API: C:java.util.concurrent.FutureTask#<init>(Runnable,V)
unsafe extern "C" fn release_task(task: *const c_void) {
    drop(Arc::from_raw(task.cast::<Task>()));
}
/// # Safety
/// Task stays retained throughout the call. Thread is the actual non-null current Thread
/// identity, retained by its running caller until return; no cancellation API exposes runner.
// API: M:java.util.concurrent.FutureTask#run()
#[no_mangle]
pub unsafe extern "C" fn native_future_task_run(task: *const c_void, thread: *const c_void) -> UncaughtFailure {
    (*task.cast::<Task>()).run(thread)
}

impl Task {
    unsafe fn run(&self, thread: *const c_void) -> UncaughtFailure {
        assert!(!thread.is_null());
        if self.state.load(Ordering::SeqCst) != NEW || self.runner.compare_exchange(
            std::ptr::null_mut(), thread.cast_mut(), Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return UncaughtFailure::success();
        }
        let _runner = Runner(&self.runner); // original finally, including a throwing done()
        let callable = self.callable.lock().unwrap().clone();
        let body = match callable { Some(body) if self.state.load(Ordering::SeqCst) == NEW => body,
            _ => return UncaughtFailure::success() };
        let result = body.call(thread);
        let terminal = if result.is_normal() { NORMAL } else { EXCEPTIONAL };
        if self.state.compare_exchange(NEW, COMPLETING, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return UncaughtFailure::success();
        }
        *self.outcome.lock().unwrap() = Some(result);
        self.state.store(terminal, Ordering::Release);
        // finishCompletion releases waiters BEFORE done(), even if done subsequently throws.
        self.finish_waiters();
        // done().get() reads the now-terminal outcome. Retains are lifetime-only operations;
        // neither the Callable nor done callback executes under an outcome/callable lock.
        let report = self.outcome.lock().unwrap().as_ref().unwrap().clone();
        let failure = self.done(&report);
        if failure.error.payload.is_null() {
            // In AOSP callable=null follows done(), and is skipped when done throws.
            let released = self.callable.lock().unwrap().take();
            drop(released);
        }
        failure
    }
}

// API: M:java.util.concurrent.FutureTask#cancel(boolean)
/// Original cancel(false) projection. This boundary never dereferences runner or interrupts
/// another Thread. finishCompletion keeps the same waiters -> done -> callable release order.
/// # Safety
/// Task is retained throughout the call. A throwing subclass done transfers its original
/// failure and skips callable clearing, just as the original finishCompletion does.
#[no_mangle]
pub unsafe extern "C" fn native_future_task_cancel_without_interrupt(task: *const c_void)
    -> native_future_task_abi::CancelOutcome {
    (*task.cast::<Task>()).cancel_without_interrupt()
}

impl Task {
    fn cancel_without_interrupt(&self) -> CancelOutcome {
        if self.state.compare_exchange(NEW, CANCELLED, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return CancelOutcome::NotCancelled;
        }
        self.finish_waiters();
        let report = Completion::cancelled();
        let failure = unsafe { self.done(&report) };
        if !failure.error.payload.is_null() {
            return CancelOutcome::Thrown(failure);
        }
        let released = self.callable.lock().unwrap().take();
        drop(released);
        CancelOutcome::Cancelled
    }
}
