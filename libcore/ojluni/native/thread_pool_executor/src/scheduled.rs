// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ScheduledThreadPoolExecutor's delayed queue and single-worker path in the shared owner.
//! AppHibernationService supplies the first real execute/schedule consumer; it does not own a
//! replacement Handler, worker or timer. No periodic scheduling is admitted on this path.
#[cfg(native_framework_libcore)]
use crate::native_thread_pool_executor_abi;
#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

use super::{allocation_failure, Condition, ConditionError, DefaultThreadFactory, Factory,
    InterruptibleLockError, Pool, ReentrantLock, TakeError, Task, WorkQueue, SHUTDOWN};
use native_thread_pool_executor_abi::{ScheduledOutcome, ScheduledPoolReference, ThreadFactory};
use native_thread_client::Thread;
#[cfg(native_core_shared_owners)]
use native_thread_client::UncaughtFailure;
use native_system_time::nano_time;
use std::{cmp::Ordering as Compare, ffi::c_void, mem::ManuallyDrop, sync::{Arc, Mutex,
    atomic::{AtomicBool, AtomicI64, Ordering}}};

static SEQUENCER: AtomicI64 = AtomicI64::new(0);

struct DelayedEntry {
    task: Arc<Task>,
    time: i64,
    sequence: i64,
}

struct DelayedState {
    heap: Vec<DelayedEntry>,
    leader: Option<Thread>,
}

// Original DelayedWorkQueue owns a sixteen-slot delayed task-reference heap, one nonfair lock,
// one leader Thread and the matching Condition. It never creates another worker or timer.
pub(super) struct DelayedWorkQueue {
    lock: ReentrantLock,
    state: Mutex<DelayedState>,
    available: Condition,
}
impl DelayedWorkQueue {
    fn new() -> Self {
        let lock = ReentrantLock::new();
        let available = lock.new_condition();
        Self { lock, state: Mutex::new(DelayedState {
            heap: Vec::with_capacity(16), leader: None,
        }), available }
    }

    fn compare(a: &DelayedEntry, b: &DelayedEntry) -> Compare {
        if a.time == b.time { return a.sequence.cmp(&b.sequence); }
        if a.time.wrapping_sub(b.time) < 0 { Compare::Less } else { Compare::Greater }
    }

    pub(super) fn size(&self) -> i32 {
        let _guard = self.lock.lock().expect("private delayed queue lock");
        self.state.lock().unwrap().heap.len() as i32
    }

    pub(super) fn offer(&self, task: Arc<Task>, time: i64, sequence: i64)
        -> Result<(), std::collections::TryReserveError> {
        let _guard = self.lock.lock().expect("private delayed queue lock");
        let mut state = self.state.lock().unwrap();
        state.heap.try_reserve(1)?;
        let entry = DelayedEntry { task, time, sequence };
        let position = state.heap.binary_search_by(|other| Self::compare(other, &entry))
            .unwrap_or_else(|position| position);
        state.heap.insert(position, entry);
        if position == 0 {
            state.leader = None;
            self.available.signal().expect("original delayed queue lock held");
        }
        Ok(())
    }

    pub(super) fn remove_same_reference(&self, task: &Arc<Task>) -> bool {
        let _guard = self.lock.lock().expect("private delayed queue lock");
        let mut state = self.state.lock().unwrap();
        let Some(index) = state.heap.iter().position(|entry| Arc::ptr_eq(&entry.task, task))
            else { return false; };
        state.heap.remove(index);
        if index == 0 {
            state.leader = None;
            self.available.signal().expect("original delayed queue lock held");
        }
        true
    }

    pub(super) fn to_array(&self) -> Vec<Arc<Task>> {
        let _guard = self.lock.lock().expect("private delayed queue lock");
        self.state.lock().unwrap().heap.iter().map(|entry| Arc::clone(&entry.task)).collect()
    }

    pub(super) fn drain_expired(&self, output: &mut Vec<Arc<Task>>) -> i32 {
        let _guard = self.lock.lock().expect("private delayed queue lock");
        let mut state = self.state.lock().unwrap();
        let mut drained = 0;
        while state.heap.first().map_or(false, |entry| entry.time.wrapping_sub(nano_time()) <= 0) {
            output.push(state.heap.remove(0).task);
            drained += 1;
        }
        drained
    }

    pub(super) unsafe fn take(&self) -> Result<Arc<Task>, TakeError> {
        let _guard = self.lock.lock_interruptibly().map_err(|error| match error {
            InterruptibleLockError::Interrupted => TakeError::Interrupted,
            InterruptibleLockError::MaximumLockCountExceeded =>
                TakeError::MaximumLockCountExceeded,
        })?;
        loop {
            let mut state = self.state.lock().unwrap();
            let Some(first) = state.heap.first() else {
                drop(state);
                self.available.await_ordinary().map_err(|error| match error {
                    ConditionError::Interrupted => TakeError::Interrupted,
                    ConditionError::IllegalMonitorState =>
                        unreachable!("original delayed queue lock held"),
                })?;
                continue;
            };
            let delay = first.time.wrapping_sub(nano_time());
            if delay <= 0 {
                let task = state.heap.remove(0).task;
                if state.leader.is_none() && !state.heap.is_empty() {
                    self.available.signal().expect("original delayed queue lock held");
                }
                return Ok(task);
            }
            if state.leader.is_some() {
                drop(state);
                self.available.await_ordinary().map_err(|_| TakeError::Interrupted)?;
            } else {
                state.leader = Some(Thread::current());
                drop(state);
                let wait = self.available.await_nanos(delay);
                let mut state = self.state.lock().unwrap();
                state.leader = None;
                if !state.heap.is_empty() {
                    self.available.signal().expect("original delayed queue lock held");
                }
                drop(state);
                if wait.is_err() { return Err(TakeError::Interrupted); }
            }
        }
    }

    pub(super) unsafe fn poll(&self, timeout_nanos: i64) -> Result<Option<Arc<Task>>, TakeError> {
        let deadline = nano_time().wrapping_add(timeout_nanos.max(0));
        let _guard = self.lock.lock_interruptibly().map_err(|error| match error {
            InterruptibleLockError::Interrupted => TakeError::Interrupted,
            InterruptibleLockError::MaximumLockCountExceeded =>
                TakeError::MaximumLockCountExceeded,
        })?;
        loop {
            let mut state = self.state.lock().unwrap();
            if let Some(first) = state.heap.first() {
                let delay = first.time.wrapping_sub(nano_time());
                if delay <= 0 { return Ok(Some(state.heap.remove(0).task)); }
            }
            let remaining = deadline.wrapping_sub(nano_time());
            if remaining <= 0 { return Ok(None); }
            let wait = state.heap.first().map_or(remaining, |first|
                first.time.wrapping_sub(nano_time()).min(remaining));
            drop(state);
            if self.available.await_nanos(wait).is_err() { return Err(TakeError::Interrupted); }
        }
    }
}
struct ScheduledThreadPoolExecutor {
    // Exactly one original TPE base object: same constructor, control state, main lock,
    // workers, factory and termination condition as fixed pools, with the actual delayed queue.
    pool: Arc<Pool>,
    _continue_periodic_after_shutdown: AtomicBool,
    _execute_delayed_after_shutdown: AtomicBool,
    _remove_on_cancel: AtomicBool,
}
impl ScheduledThreadPoolExecutor {
    unsafe fn delayed_execute(&self, task: &Arc<Task>, delay_nanos: i64) -> ScheduledOutcome {
        // ScheduledFutureTask constructor evaluates triggerTime and sequencer before
        // delayedExecute performs its initial shutdown rejection check.
        let time = nano_time().wrapping_add(delay_nanos.max(0));
        let sequence = SEQUENCER.fetch_add(1, Ordering::SeqCst);
        if self.pool.ctl.load(Ordering::SeqCst) >= SHUTDOWN {
            return ScheduledOutcome::Rejected;
        }
        let WorkQueue::Delayed { queue } = &self.pool.queue else { unreachable!("scheduled queue") };
        if let Err(error) = queue.offer(Arc::clone(task), time, sequence) {
            return ScheduledOutcome::Thrown(allocation_failure(&error));
        }
        // This service never invokes shutdown/shutdownNow. The delayed-after-shutdown policy
        // remains in the original object, but no false cancellation branch is published here.
        let workers = self.pool.worker_count();
        let started = if workers < self.pool.core { self.pool.add_worker(None, true) }
            else if workers == 0 { self.pool.add_worker(None, false) }
            else { Ok(false) };
        match started { Ok(_) => ScheduledOutcome::Accepted,
            Err(error) => ScheduledOutcome::Thrown(error) }
    }
}
fn new_scheduled_pool(core: i32, factory: impl FnOnce() -> Factory) -> Option<Arc<ScheduledThreadPoolExecutor>> {
    let queue = WorkQueue::Delayed { queue: Box::new(DelayedWorkQueue::new()) };
    let pool = Pool::new(core, i32::MAX, 10_000_000, queue, factory())?;
    // The subclass initializes its fields after super(). Construction starts no worker.
    Some(Arc::new(ScheduledThreadPoolExecutor { pool,
        _continue_periodic_after_shutdown: AtomicBool::new(false),
        _execute_delayed_after_shutdown: AtomicBool::new(true),
        _remove_on_cancel: AtomicBool::new(false) }))
}

/// # Safety
/// Original current Thread/group construction is complete. A non-null result transfers one
/// scheduled handle, never a fixed handle; release only with native_scheduled_thread_pool_release.
#[no_mangle]
pub unsafe extern "C" fn native_scheduled_thread_pool_create(core: i32, factory: *const ThreadFactory,
    source: *const native_application_abi::Reference)
    -> ScheduledPoolReference {
    let Some(pool) = new_scheduled_pool(core, || {
        if factory.is_null() { Factory::Default(DefaultThreadFactory::new()) }
        else { Factory::Named { factory: factory.read(), source: source.as_ref().cloned() } }
    }) else {
        return ScheduledPoolReference { scheduled: std::ptr::null(), base: std::ptr::null() };
    };
    let base = Arc::as_ptr(&pool.pool).cast();
    let scheduled = Arc::into_raw(pool).cast();
    ScheduledPoolReference { scheduled, base }
}
/// # Safety
/// Borrow a live scheduled handle; the added reference must be released through its owner.
#[no_mangle]
pub unsafe extern "C" fn native_scheduled_thread_pool_retain(pool: *const c_void) {
    Arc::increment_strong_count(pool.cast::<ScheduledThreadPoolExecutor>());
}
/// # Safety
/// Consume one scheduled reference. No callers may continue using that reference. This is not
/// shutdown/finalize; queued tasks and live workers retain the original pool independently.
#[no_mangle]
pub unsafe extern "C" fn native_scheduled_thread_pool_release(pool: *const c_void) {
    drop(Arc::from_raw(pool.cast::<ScheduledThreadPoolExecutor>()));
}
/// # Safety
/// Borrows a live scheduled handle; observes the same TPE ctl state as task submission.
#[no_mangle]
pub unsafe extern "C" fn native_scheduled_thread_pool_is_shutdown(pool: *const c_void) -> bool {
    (&*pool.cast::<ScheduledThreadPoolExecutor>()).pool.ctl.load(Ordering::SeqCst) >= SHUTDOWN
}
/// # Safety
/// Borrows one scheduled pool and one task reference. Both stay live through return; a queued
/// acceptance takes its own task reference and starts the original TPE worker if needed.
#[no_mangle]
pub unsafe extern "C" fn native_scheduled_thread_pool_schedule(pool: *const c_void,
    task: *const c_void, delay_nanos: i64) -> ScheduledOutcome {
    let pool = ManuallyDrop::new(Arc::from_raw(pool.cast::<ScheduledThreadPoolExecutor>()));
    let task = ManuallyDrop::new(Arc::from_raw(task.cast::<Task>()));
    pool.delayed_execute(&task, delay_nanos)
}

/// Direct Rust handle to the same ScheduledThreadPoolExecutor subclass and TPE base.
#[cfg(native_core_shared_owners)]
#[derive(Clone)]
pub struct RustScheduledPool(Arc<ScheduledThreadPoolExecutor>);
#[cfg(native_core_shared_owners)]
type Source = Mutex<Option<Arc<dyn std::any::Any + Send + Sync>>>;
#[cfg(native_core_shared_owners)]
struct RustCallableBody {
    callable: Option<Arc<dyn native_future_task_abi::RustCallable>>,
    source: std::sync::Weak<Source>,
}
#[cfg(native_core_shared_owners)]
impl native_future_task_abi::RustCallable for RustCallableBody {
    unsafe fn call(&self, thread: *const c_void) -> native_future_task_abi::Completion {
        self.callable.as_ref().expect("live Callable").call(thread)
    }
}
#[cfg(native_core_shared_owners)]
impl Drop for RustCallableBody {
    fn drop(&mut self) {
        let source = self.source.upgrade().and_then(|source| source.lock().unwrap().take());
        // Last running Callable postpones clearing until invocation returns. The producer
        // remains rooted through its callable's complete destructor return.
        drop(self.callable.take());
        drop(source);
    }
}
#[cfg(native_core_shared_owners)]
impl RustScheduledPool {
    /// Original lazy custom-factory constructor; no Thread or default factory is created.
    pub fn new(core: i32, factory: Arc<dyn super::RustThreadFactory>) -> Option<Self> {
        new_scheduled_pool(core, || Factory::Rust(factory)).map(Self)
    }
    /// Original scheduled-pool constructor with the default thread factory.
    #[cfg(native_framework_libcore)]
    pub fn new_default(core: i32) -> Option<Self> {
        new_scheduled_pool(core, || Factory::Default(DefaultThreadFactory::new())).map(Self)
    }

    /// Schedule an original Runnable on this owner, retaining its actual FutureTask.
    #[cfg(native_framework_libcore)]
    pub fn schedule_runnable<F>(&self, run: F, delay_nanos: i64)
        -> Result<super::FutureTask, super::ExecuteError>
        where F: Fn() -> native_future_task_abi::Completion + Send + Sync + 'static {
        struct Runnable<F>(F);
        impl<F> native_future_task_abi::RustCallable for Runnable<F>
            where F: Fn() -> native_future_task_abi::Completion + Send + Sync + 'static {
            unsafe fn call(&self, _thread: *const c_void) -> native_future_task_abi::Completion {
                (self.0)()
            }
        }
        let future = super::FutureTask::from_callable(Arc::new(Runnable(run)));
        let task = Arc::new(Task::Future(future.clone()));
        match unsafe { self.0.delayed_execute(&task, delay_nanos) } {
            ScheduledOutcome::Accepted => Ok(future),
            ScheduledOutcome::Rejected => Err(super::ExecuteError(
                native_thread_pool_executor_abi::Outcome::Rejected,
            )),
            ScheduledOutcome::Thrown(error) => Err(super::ExecuteError(
                native_thread_pool_executor_abi::Outcome::Thrown(error),
            )),
        }
    }

    /// Same live ctl state, not an independent shutdown flag.
    pub fn is_shutdown(&self) -> bool { self.0.pool.ctl.load(Ordering::SeqCst) >= SHUTDOWN }
    /// Schedule one original Callable/source using Rust directly. Queue lease is outward;
    /// the Callable's inward source binding is weak until the original clear point.
    /// # Safety
    /// Current Thread setup is complete; Callable stays loaded and does not unwind.
    pub unsafe fn schedule(&self, callable: Arc<dyn native_future_task_abi::RustCallable>,
        delay_nanos: i64, source: Arc<dyn std::any::Any + Send + Sync>)
        -> Result<super::FutureTask, ScheduledOutcome> {
        let source = Arc::new(Mutex::new(Some(source)));
        let body = Arc::new(RustCallableBody { callable: Some(callable), source: Arc::downgrade(&source) });
        #[cfg(native_framework_libcore)]
        let future = super::FutureTask::from_callable(body);
        #[cfg(not(native_framework_libcore))]
        let future = super::FutureTask::from_owned(crate::native_future_task::create_rust(body));
        let task = Arc::new(Task::ScheduledRust { future: future.clone(), _source: source });
        match self.0.delayed_execute(&task, delay_nanos) {
            ScheduledOutcome::Accepted => Ok(future),
            error => Err(error),
        }
    }
    /// Original shutdownNow; returned tasks are dropped, never implicitly cancelled.
    pub fn shutdown_now(&self) -> Result<(), UncaughtFailure> {
        use super::shutdown::ShutdownNowError;
        self.0.pool.shutdown_now().map(drop).map_err(|error| match error {
            ShutdownNowError::Thrown(error) => error,
            ShutdownNowError::Blocker(error) =>
                native_thread_pool_executor_abi::interruption_failure(error),
        })
    }
}
