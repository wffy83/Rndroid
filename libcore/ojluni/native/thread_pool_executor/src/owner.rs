// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! ThreadPoolExecutor.java LBQ/nonfair-SynchronousQueue paths, including timed worker culling. This is the pool
//! owner, not AsyncTask/FutureTask/coroutine policy. Those producers supply their own run body.
//! Arbitrary nullable/already-started factories and setters other than core timeout remain unimplemented.
//! Live core workers retain their pool, as in AOSP. Handle Drop is NOT shutdown/finalize.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_thread_pool_executor;
#[cfg(not(native_framework_libcore))]
extern crate native_aqs_exclusive;
#[cfg(not(native_framework_libcore))]
extern crate native_default_thread_factory;
#[cfg(not(native_framework_libcore))]
extern crate native_future_task;
#[cfg(not(native_framework_libcore))]
extern crate native_java_lang_object;
#[cfg(not(native_framework_libcore))]
extern crate native_synchronous_queue_client;
#[cfg(not(native_framework_libcore))]
extern crate native_throwable_sdk_owner;

#[cfg(native_framework_libcore)]
use crate::native_thread_pool_executor_abi;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_thread_pool_executor_abi::{Outcome, FactoryOutcome, ThreadFactory, AwaitOutcome,
    ShutdownOutcome, interruption_failure};
pub use native_thread_pool_executor_abi::CoreTimeoutOutcome;
use crate::native_aqs_exclusive::Exclusive;
use crate::native_default_thread_factory::DefaultThreadFactory;
#[cfg(native_core_oj_image)]
use crate::native_linked_blocking_queue::{DrainError, LinkedBlockingQueue, OfferError, TakeError};
#[cfg(not(native_core_oj_image))]
use native_linked_blocking_queue::{DrainError, LinkedBlockingQueue, OfferError, TakeError};
#[cfg(native_core_oj_image)]
use crate::native_reentrant_lock::{Condition, ConditionError, InterruptibleLockError, ReentrantLock};
#[cfg(not(native_core_oj_image))]
use native_reentrant_lock::{Condition, ConditionError, InterruptibleLockError, ReentrantLock};
#[cfg(native_framework_libcore)]
use crate::native_synchronous_queue::SynchronousQueue;
#[cfg(not(native_framework_libcore))]
use crate::native_synchronous_queue_client::SynchronousQueue;
use native_thread_client::{Thread, Run, ThreadTarget, UncaughtFailure, interrupted, start_failure_uncaught};
/// Thread references and operations consumed by same-platform executors.
#[cfg(native_core_shared_owners)]
pub mod native_thread_client {
    pub use ::native_thread_client::{
        ConstructionError, DispatchResult, Failure, OutputResult, Run, RustRun, SleepError,
        StackTrace, StartResult, Thread, ThreadTarget, UncaughtFailure, UncaughtHandler, interrupted,
        pend_original_exception, sleep, start_failure_uncaught, take_pending_exception,
    };
}
use native_throwable_print_abi::leaf;
use native_throwable_text_abi::{Description, describe_display};
use std::{ffi::c_void, mem::ManuallyDrop, sync::{Arc, Mutex, Weak,
    atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering}}};
const COUNT_MASK: i32 = (1 << 29) - 1;
const RUNNING: i32 = -(1 << 29);
const SHUTDOWN: i32 = 0;
const STOP: i32 = 1 << 29;
const TIDYING: i32 = 2 << 29;
const TERMINATED: i32 = 3 << 29;
mod scheduled;
#[cfg(native_core_shared_owners)]
pub use scheduled::RustScheduledPool;
#[cfg(native_framework_libcore)]
use crate::native_handler_runtime_owner::write_uncaught_description;
#[cfg(native_framework_libcore)]
mod execution_error;
#[cfg(native_framework_libcore)]
pub use execution_error::ExecuteError;
#[cfg(native_framework_libcore)]
pub use crate::native_future_task::FutureTask;
#[cfg(all(not(native_framework_libcore), native_core_shared_owners))]
pub use native_future_task_client::FutureTask;
#[cfg(not(native_core_shared_owners))]
use native_future_task_client::FutureTask;
#[cfg(native_core_shared_owners)]
pub use native_future_task_abi::{RustCallable, Completion, Value};
#[cfg(native_core_shared_owners)]
pub use native_thread_pool_executor_abi::ScheduledOutcome;
mod shutdown;
#[cfg(native_framework_libcore)]
pub use shutdown::ShutdownNowError;
mod sdk_constructor;
mod submit;
#[cfg(native_core_shared_owners)]
mod rust_pool;
#[cfg(native_core_shared_owners)]
pub use rust_pool::{RustThreadPool, RustRunnable};
#[cfg(native_framework_libcore)]
pub use rust_pool::StoppedTasks;
#[cfg(native_framework_libcore)]
mod single_thread_finalizer;
#[cfg(native_framework_libcore)]
pub use rust_pool::{new_single_thread_executor, RunnableTask, SingleThreadExecutor};
enum Task {
    // Same newTaskFor Future, without a client-owned callback wrapper.
    Future(FutureTask),
    #[cfg(native_core_shared_owners)]
    Rust(Arc<dyn RustRunnable>),
    #[cfg(native_framework_libcore)]
    ThreadRunnable(Arc<dyn native_thread_client::RustRun>),
    Sdk { body: Run, original:Option<native_thread_pool_executor_abi::Object>,
        source: Option<native_application_abi::Reference> },
    #[cfg(native_core_shared_owners)]
    ScheduledRust { future: FutureTask,
        _source: Arc<Mutex<Option<Arc<dyn std::any::Any + Send + Sync>>>> },
}
impl Task {
    unsafe fn run(&self, thread: *const c_void) -> UncaughtFailure { match self {
        Self::Future(future) => future.run(thread),
        #[cfg(native_core_shared_owners)]
        Self::Rust(body) => match body.run() {
            Ok(()) => UncaughtFailure::success(),
            Err(error) => match error.uncaught() {
                Some(original) => original,
                // Actual Native/opaque/pending failures may have no Throwable
                // readout. Reuse Runtime's existing owned exceptional transport:
                // clone_failure retains that same source/error before the
                // temporary Completion releases it. Its unavailable readout
                // and unsupported printer stay explicit, never panic or a
                // fabricated Java Throwable/stack/catch fact.
                None => error.into_future_completion().clone_failure(),
            },
        },
        #[cfg(native_framework_libcore)]
        Self::ThreadRunnable(body) => body.run(thread),
        Self::Sdk { body, .. } => (body.invoke)(body.context, thread),
        #[cfg(native_core_shared_owners)]
        Self::ScheduledRust { future, .. } => future.run(thread),
    } }
}
unsafe impl Send for Task {}
unsafe impl Sync for Task {}
impl Drop for Task {
    fn drop(&mut self) { match self {
        Self::Future(_) => {},
        #[cfg(native_core_shared_owners)]
        Self::Rust(_) => {},
        #[cfg(native_framework_libcore)]
        Self::ThreadRunnable(_) => {},
        // Includes the stateless client's Queued wrapper: its release can destroy the last
        // Future. Keep an outer resident root until that APP release function itself returns.
        Self::Sdk { body, .. } => unsafe { (body.release)(body.context); },
        #[cfg(native_core_shared_owners)]
        Self::ScheduledRust { .. } => {},
    } }
}
struct State {
    // Only identity add/remove and counts are used here, not observable iteration ordering.
    workers: Vec<Arc<Worker>>,
    largest_pool_size: i32,
    completed_tasks: i64,
}
enum Factory {
    Default(DefaultThreadFactory),
    Named { factory: ThreadFactory, source: Option<native_application_abi::Reference> },
    #[cfg(native_core_shared_owners)]
    Rust(Arc<dyn RustThreadFactory>),
}
/// Internal ThreadFactory of the same original pool, not an SDK callback slot.
#[cfg(native_core_shared_owners)]
pub trait RustThreadFactory: Send + Sync {
    /// # Safety
    /// Current Thread setup is complete; target stays loaded and does not unwind.
    unsafe fn new_thread(&self, body: Arc<dyn native_thread_client::RustRun>)
        -> Result<Thread, UncaughtFailure>;
}
unsafe impl Send for Factory {}
unsafe impl Sync for Factory {}
impl Drop for Factory {
    fn drop(&mut self) {
        // Named's resident source field drops only after APP factory release returns.
        if let Self::Named { factory, .. } = self { unsafe { (factory.release)(factory.context); } }
    }
}
struct Pool {
    identity_hash: AtomicI32,
    ctl: AtomicI32,
    core: i32,
    main_lock: ReentrantLock,
    state: Mutex<State>,
    queue: WorkQueue,
    factory: Factory,
    maximum: i32,
    keep_alive_ns: i64,
    allow_core_timeout: AtomicBool,
    termination: Condition,
}
enum WorkQueue {
    Fixed(LinkedBlockingQueue<Arc<Task>>),
    Direct(SynchronousQueue<Arc<Task>>),
    Delayed { queue: Box<scheduled::DelayedWorkQueue> },
}
impl WorkQueue {
    fn size(&self) -> i32 { match self {
        Self::Direct(_) => 0,
        Self::Fixed(queue) => queue.size(),
        Self::Delayed { queue } => queue.size(),
    } }
    fn offer(&self, task: Arc<Task>) -> Result<(), OfferError<Arc<Task>>> {
        match self { Self::Direct(queue) => queue.offer(task).map_err(OfferError::Full),
            Self::Fixed(queue) => queue.offer(task),
            Self::Delayed { .. } => unreachable!("scheduled tasks use delayedExecute"), }
    }
    unsafe fn take_ordinary(&self) -> Result<Arc<Task>, TakeError> {
        match self { Self::Direct(queue) => queue.receive(None).map(|value| value.expect("untimed take"))
                .map_err(|_| TakeError::Interrupted),
            Self::Fixed(queue) => queue.take_ordinary(),
            Self::Delayed { queue } => queue.take(), }
    }
    unsafe fn poll_ordinary(&self, nanos: i64) -> Result<Option<Arc<Task>>, TakeError> {
        match self { Self::Direct(queue) => queue.receive(Some(nanos)).map_err(|_| TakeError::Interrupted),
            Self::Fixed(queue) => queue.poll_ordinary(nanos),
            Self::Delayed { queue } => queue.poll(nanos), }
    }
    fn remove_same_reference(&self, task: &Arc<Task>) -> Result<bool, TakeError> {
        match self { Self::Direct(_) => Ok(false),
            Self::Fixed(queue) => queue.remove_same_reference(task),
            Self::Delayed { queue } => Ok(queue.remove_same_reference(task)), }
    }
    fn drain_to(&self, output: &mut Vec<Arc<Task>>) -> Result<i32, DrainError> {
        // Only nonblocking offers are admitted: there is never a waiting DATA producer to drain.
        match self { Self::Direct(_) => Ok(0),
            Self::Fixed(queue) => queue.drain_to(output),
            Self::Delayed { queue } => Ok(queue.drain_expired(output)), }
    }
    fn to_array(&self) -> Result<Vec<Arc<Task>>, DrainError> {
        match self { Self::Direct(_) => Ok(Vec::new()),
            Self::Fixed(queue) => queue.to_array(),
            Self::Delayed { queue } => Ok(queue.to_array()), }
    }
}
struct Worker {
    pool: Arc<Pool>,
    sync: Exclusive,
    first_task: Mutex<Option<Arc<Task>>>,
    thread: Mutex<Option<Thread>>,
    completed: AtomicI64,
}
impl Worker {
    fn try_lock(&self) -> bool {
        if !self.sync.compare_state(0, 1) { return false; }
        self.sync.set_owner(Some(Thread::current()));
        true
    }
    fn lock(&self) {
        self.sync.acquire(|| {
            if !self.sync.compare_state(0, 1) { return false; }
            self.sync.set_owner(Some(Thread::current()));
            true
        });
    }
    fn unlock(&self) {
        self.sync.release::<std::convert::Infallible>(|| {
            self.sync.set_owner(None);
            self.sync.set_state(0);
            Ok(true)
        }).unwrap();
    }
}
unsafe fn release_failure(failure: UncaughtFailure) {
    if !failure.error.payload.is_null() {
        failure.error.destroy.expect("original failure owner")(failure.error.payload);
    }
}
unsafe fn allocation_failure(error: &std::collections::TryReserveError) -> UncaughtFailure {
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    let trace = native_stack_trace_capture();
    let description = Description::described("java.lang.OutOfMemoryError",
        (error as *const std::collections::TryReserveError).cast(),
        describe_display::<std::collections::TryReserveError>);
    let describe = if description.code() == 0 {
        Some(leaf::native_throwable_leaf_describe_utf8 as native_throwable_text_abi::Describe)
    } else { None };
    let payload = leaf::native_throwable_leaf_create(description, trace);
    UncaughtFailure { error: native_thread_client::Failure { payload,
        destroy: Some(leaf::native_throwable_leaf_release), describe }, thread_death: false,
        print_stack: Some(leaf::native_throwable_leaf_print),
        readout: native_throwable_print_abi::BorrowedException { context: payload,
            operations: native_throwable_print_abi::LocalExceptionReadout { print_no_args: None,
                describe, print_stack: Some(leaf::native_throwable_leaf_print),
                leaf_view: Some(leaf::native_throwable_leaf_view),
                root_view: None, get_cause: None, unknown_host: false, dead_system: false,
                java_error: true, thread_death: false, runtime_exception: false } } }
}
unsafe extern "C" fn release_worker_body(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Weak<Worker>>()));
}
unsafe extern "C" fn run_worker_body(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
    run_worker(&*context.cast::<Weak<Worker>>())
}
#[cfg(any(native_core_shared_owners, native_framework_libcore))]
struct RustWorker(Weak<Worker>);
#[cfg(any(native_core_shared_owners, native_framework_libcore))]
impl native_thread_client::RustRun for RustWorker {
    unsafe fn run(&self, _: *const c_void) -> UncaughtFailure { run_worker(&self.0) }
}
unsafe fn run_worker(binding: &Weak<Worker>) -> UncaughtFailure {
    let worker = binding.upgrade().expect("admitted worker");
    let mut task = worker.first_task.lock().unwrap().take();
    worker.unlock(); // Original initial state -1 -> 0, before getTask/run.
    let current = Thread::current();
    let mut abrupt = true;
    let failure = loop {
        if task.is_none() {
            task = worker.pool.get_task();
            if task.is_none() { abrupt = false; break UncaughtFailure::success(); }
        }
        worker.lock();
        // Original STOP recheck closes shutdownNow racing with Thread.interrupted().
        if (worker.pool.ctl.load(Ordering::SeqCst) >= STOP
            || (interrupted() && worker.pool.ctl.load(Ordering::SeqCst) >= STOP))
            && !current.is_interrupted() {
            let failure = current.interrupt();
            assert!(failure.payload.is_null(), "original self interrupt has no blocker callback");
        }
        let failure = task.as_ref().unwrap().run(current.as_ptr());
        task = None;
        worker.completed.fetch_add(1, Ordering::SeqCst);
        worker.unlock();
        if !failure.error.payload.is_null() { break failure; }
    };
    // Abrupt exits replace before uncaught dispatch; orderly getTask exits already decremented.
    match worker.pool.worker_exit(&worker, abrupt) {
        Ok(()) => failure,
        Err(replacement) => { release_failure(failure); replacement },
    }
}
impl Pool {
    fn new(core: i32, maximum: i32, keep_alive_ns: i64, queue: WorkQueue,
        factory: Factory) -> Option<Arc<Self>> {
        // TPE field initialization precedes its constructor checks. Queue and default factory
        // have already been constructed by the delegating constructor, in that order.
        let ctl = AtomicI32::new(RUNNING);
        let main_lock = ReentrantLock::new();
        let state = Mutex::new(State { workers: Vec::new(), largest_pool_size: 0,
            completed_tasks: 0 });
        let termination = main_lock.new_condition();
        if core < 0 || maximum <= 0 || maximum < core || keep_alive_ns < 0 { return None; }
        Some(Arc::new(Self { identity_hash: AtomicI32::new(0), ctl, core, main_lock, state, queue, factory,
            maximum, keep_alive_ns, allow_core_timeout: AtomicBool::new(false),
            termination }))
    }
    fn worker_count(&self) -> i32 { self.ctl.load(Ordering::SeqCst) & COUNT_MASK }
    fn remove_worker(state: &mut State, worker: &Arc<Worker>) -> Option<Arc<Worker>> {
        state.workers.iter().position(|candidate| Arc::ptr_eq(candidate, worker))
            .map(|index| state.workers.remove(index))
    }
    fn add_failed(&self, worker: Option<&Arc<Worker>>) -> Result<(), UncaughtFailure> {
        let (removed, termination) = {
            let _main = self.main_lock.lock().expect("private pool holds");
            let removed = worker.and_then(|worker|
                Self::remove_worker(&mut self.state.lock().unwrap(), worker));
            self.ctl.fetch_sub(1, Ordering::SeqCst);
            (removed, self.try_terminate())
        };
        drop(removed); // No producer/context release under either pool lock.
        termination
    }
    unsafe fn construct_worker_thread(&self, worker: &Arc<Worker>) -> Result<Thread, UncaughtFailure> {
        let sdk_target = || ThreadTarget::from_raw(Run {
            context: Box::into_raw(Box::new(Arc::downgrade(worker))).cast(),
            invoke: run_worker_body, release: release_worker_body,
        });
        match &self.factory {
            #[cfg(native_framework_libcore)]
            Factory::Default(factory) => factory.new_thread(Arc::new(RustWorker(Arc::downgrade(worker))))
                .map_err(|error| error.uncaught().expect("original factory constructor source")),
            #[cfg(not(native_framework_libcore))]
            Factory::Default(factory) => factory.new_thread(sdk_target())
                .map_err(|error| error.uncaught().expect("original factory constructor source")),
            #[cfg(native_core_shared_owners)]
            Factory::Rust(factory) => factory.new_thread(Arc::new(RustWorker(Arc::downgrade(worker)))),
            Factory::Named { factory, .. } => match (factory.new_thread)(factory.context, sdk_target()) {
                FactoryOutcome::Constructed(thread) => Ok(Thread::from_owned(thread)),
                FactoryOutcome::Thrown(error) => Err(error),
            },
        }
    }
    unsafe fn add_worker(self: &Arc<Self>, first: Option<Arc<Task>>, core: bool) -> Result<bool, UncaughtFailure> {
        loop {
            let c = self.ctl.load(Ordering::SeqCst);
            if c >= SHUTDOWN && (c >= STOP || first.is_some() || self.queue.size() == 0) {
                return Ok(false);
            }
            let limit = if core { self.core } else { self.maximum };
            if c & COUNT_MASK >= limit & COUNT_MASK { return Ok(false); }
            if self.ctl.compare_exchange(c, c + 1, Ordering::SeqCst, Ordering::SeqCst).is_ok() { break; }
        }
        let has_first = first.is_some();
        let worker = Arc::new(Worker { pool: self.clone(), sync: Exclusive::new(),
            first_task: Mutex::new(first), thread: Mutex::new(None), completed: AtomicI64::new(0) });
        worker.sync.set_state(-1);
        // Weak target avoids Worker->Thread->Worker refcount cycles. The pool owns the worker
        // before Thread.start, and run upgrades it for the full execution/exit interval.
        let result = self.construct_worker_thread(&worker);
        let thread = match result {
            Ok(thread) => thread,
            Err(error) => {
                if let Err(replacement) = self.add_failed(None) {
                    release_failure(error);
                    return Err(replacement);
                }
                return Err(error);
            }
        };
        *worker.thread.lock().unwrap() = Some(thread.clone());
        let added = {
            let _main = self.main_lock.lock().expect("private pool holds");
            let c = self.ctl.load(Ordering::SeqCst);
            if c >= SHUTDOWN && (c >= STOP || has_first) {
                Ok(false)
            } else {
                // Both admitted factories construct a fresh unpublished original Thread.
                debug_assert!(!thread.started() && !thread.is_alive());
                let mut state = self.state.lock().unwrap();
                match state.workers.try_reserve(1) {
                    Err(error) => Err(allocation_failure(&error)),
                    Ok(()) => {
                        state.workers.push(worker.clone());
                        state.largest_pool_size = state.largest_pool_size.max(state.workers.len() as i32);
                        Ok(true)
                    }
                }
            }
        };
        match added {
            Ok(true) => (),
            Ok(false) => { self.add_failed(Some(&worker))?; return Ok(false); }
            Err(error) => {
                if let Err(replacement) = self.add_failed(Some(&worker)) {
                    release_failure(error);
                    return Err(replacement);
                }
                return Err(error);
            }
        }
        let started = thread.start(); // outside mainLock, after worker registration
        if started.code != 0 {
            self.add_failed(Some(&worker))?;
            return Err(start_failure_uncaught(&started).expect("original start source"));
        }
        Ok(true)
    }
    unsafe fn worker_exit(self: &Arc<Self>, worker: &Arc<Worker>, abrupt: bool) -> Result<(), UncaughtFailure> {
        if abrupt { self.ctl.fetch_sub(1, Ordering::SeqCst); }
        let removed = {
            let _main = self.main_lock.lock().expect("private pool holds");
            let mut state = self.state.lock().unwrap();
            state.completed_tasks = state.completed_tasks.wrapping_add(worker.completed.load(Ordering::SeqCst));
            Self::remove_worker(&mut state, worker)
        };
        drop(removed);
        self.try_terminate()?;
        let c = self.ctl.load(Ordering::SeqCst);
        if c < STOP {
            if !abrupt {
                let mut minimum = if self.allow_core_timeout.load(Ordering::SeqCst) { 0 } else { self.core };
                if minimum == 0 && self.queue.size() != 0 { minimum = 1; }
                if c & COUNT_MASK >= minimum { return Ok(()); }
            }
            self.add_worker(None, false)?;
        }
        Ok(())
    }
    unsafe fn execute(self: &Arc<Self>, task: &Arc<Task>) -> Outcome {
        if self.worker_count() < self.core {
            match self.add_worker(Some(task.clone()), true) {
                Ok(true) => return Outcome::Accepted,
                Ok(false) => (),
                Err(error) => return Outcome::Thrown(error),
            }
        }
        if self.ctl.load(Ordering::SeqCst) >= SHUTDOWN { return Outcome::Rejected; }
        match self.queue.offer(task.clone()) {
            Ok(()) => {
                if self.ctl.load(Ordering::SeqCst) >= SHUTDOWN
                    && self.queue.remove_same_reference(task).expect("private queue holds") {
                    if let Err(error) = self.try_terminate() { return Outcome::Thrown(error); }
                    return Outcome::Rejected;
                }
                if self.worker_count() == 0 {
                    if let Err(error) = self.add_worker(None, false) { return Outcome::Thrown(error); }
                }
                Outcome::Accepted
            }
            Err(OfferError::Full(returned)) => {
                drop(returned);
                match self.add_worker(Some(task.clone()), false) {
                    Ok(true) => Outcome::Accepted, Ok(false) => Outcome::Rejected,
                    Err(error) => Outcome::Thrown(error),
                }
            }
            Err(OfferError::MaximumLockCountExceeded(_)) => unreachable!("private queue holds"),
        }
    }
    unsafe fn get_task(&self) -> Option<Arc<Task>> {
        let mut timed_out = false;
        loop {
            let c = self.ctl.load(Ordering::SeqCst);
            if c >= SHUTDOWN && (c >= STOP || self.queue.size() == 0) {
                self.ctl.fetch_sub(1, Ordering::SeqCst);
                return None;
            }
            let count = c & COUNT_MASK;
            let timed = self.allow_core_timeout.load(Ordering::SeqCst) || count > self.core;
            if (count > self.maximum || (timed && timed_out))
                && (count > 1 || self.queue.size() == 0) {
                if self.ctl.compare_exchange(c, c - 1, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                    return None;
                }
                continue;
            }
            let result = if timed { self.queue.poll_ordinary(self.keep_alive_ns) }
                else { self.queue.take_ordinary().map(Some) };
            match result {
                Ok(Some(task)) => return Some(task),
                Ok(None) => timed_out = true,
                Err(TakeError::Interrupted) => timed_out = false,
                Err(TakeError::MaximumLockCountExceeded) => unreachable!("private queue holds"),
            }
        }
    }
    fn interrupt_idle_workers(&self, only_one: bool) -> Result<(), UncaughtFailure> {
        let _main = self.main_lock.lock().expect("private pool holds");
        // mainLock preserves membership while no foreign operation holds the field mutex.
        let count = self.state.lock().unwrap().workers.len();
        for index in 0..count {
            let worker = self.state.lock().unwrap().workers[index].clone();
            let thread = worker.thread.lock().unwrap().as_ref().unwrap().clone();
            if !thread.is_interrupted() && worker.try_lock() {
                let failure = thread.interrupt();
                worker.unlock();
                // Worker unlock is the original finally, including interruptor failure.
                // Android has no SecurityManager; an opaque callback failure is not evidence
                // of the SecurityException branch and must escape with its original lease.
                if !failure.payload.is_null() { return Err(interruption_failure(failure)); }
            }
            if only_one { break; }
        }
        Ok(())
    }
    fn allow_core_thread_timeout(&self, value: bool) -> CoreTimeoutOutcome {
        if value && self.keep_alive_ns <= 0 { return CoreTimeoutOutcome::InvalidKeepAlive; }
        if value != self.allow_core_timeout.load(Ordering::SeqCst) {
            self.allow_core_timeout.store(value, Ordering::SeqCst);
            if value {
                if let Err(error) = self.interrupt_idle_workers(false) {
                    return CoreTimeoutOutcome::Thrown(error);
                }
            }
        }
        CoreTimeoutOutcome::Updated
    }
    fn try_terminate(&self) -> Result<(), UncaughtFailure> {
        loop {
            let c = self.ctl.load(Ordering::SeqCst);
            if !(SHUTDOWN..TIDYING).contains(&c) || (c < STOP && self.queue.size() != 0) { return Ok(()); }
            if c & COUNT_MASK != 0 { return self.interrupt_idle_workers(true); }
            let _main = self.main_lock.lock().expect("private pool holds");
            if self.ctl.compare_exchange(c, TIDYING, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                // Fixed ThreadPoolExecutor inherits the empty terminated hook.
                self.ctl.store(TERMINATED, Ordering::SeqCst);
                self.termination.signal_all().expect("original mainLock held");
                return Ok(());
            }
        }
    }
    fn shutdown(&self) -> Result<(), UncaughtFailure> {
        {
            let _main = self.main_lock.lock().expect("private pool holds");
            loop {
                let c = self.ctl.load(Ordering::SeqCst);
                if c >= SHUTDOWN || self.ctl.compare_exchange(c, c & COUNT_MASK,
                    Ordering::SeqCst, Ordering::SeqCst).is_ok() { break; }
            }
            self.interrupt_idle_workers(false)?;
            // Android checkShutdownAccess and fixed-pool onShutdown are empty.
        }
        self.try_terminate()
    }
    fn await_termination(&self, mut nanos: i64) -> AwaitOutcome {
        let _main = self.main_lock.lock().expect("private pool holds");
        while self.ctl.load(Ordering::SeqCst) < TERMINATED {
            if nanos <= 0 { return AwaitOutcome::TimedOut; }
            match self.termination.await_nanos(nanos) {
                Ok(remaining) => nanos = remaining,
                Err(error) => return AwaitOutcome::Thrown(error.into_uncaught()),
            }
        }
        AwaitOutcome::Terminated
    }
}
/// # Safety
/// Borrows a live fixed-pool handle, on an attached original Thread.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_shutdown(pool: *const c_void) -> ShutdownOutcome {
    match (*pool.cast::<Pool>()).shutdown() {
        Ok(()) => ShutdownOutcome::Completed,
        Err(error) => ShutdownOutcome::Thrown(error),
    }
}
/// # Safety
/// Borrows a live fixed-pool handle through the wait. Transfers any original AQS exception
/// after reacquiring/releasing mainLock; no stack is recaptured at this boundary.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_await_termination(pool: *const c_void, nanos: i64) -> AwaitOutcome {
    (*pool.cast::<Pool>()).await_termination(nanos)
}
/// # Safety
/// Original current Thread/group construction is complete. Does not certify RuntimeInit.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_fixed_create(size: i32, failure: *mut *mut c_void) -> *const c_void {
    let queue = WorkQueue::Fixed(LinkedBlockingQueue::new());
    let factory = DefaultThreadFactory::new();
    sdk_constructor::publish(Pool::new(size, size, 0, queue, Factory::Default(factory)), failure)
}
/// # Safety
/// Same current Thread requirements as fixed_create. Takes a provider reference on all paths.
/// The supplied factory obeys the fresh-thread/body-transfer contract of with_named_factory;
/// its callbacks are thread-safe, cannot unwind, and remain loaded until release.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_fixed_create_with_factory(
    size: i32, factory: ThreadFactory, failure: *mut *mut c_void) -> *const c_void {
    let queue = WorkQueue::Fixed(LinkedBlockingQueue::new());
    sdk_constructor::publish(Pool::new(size, size, 0, queue, Factory::Named { factory, source: None }), failure)
}
/// # Safety
/// Transfers the same original named factory as fixed_create_with_factory. This is the
/// unbounded LBQ constructor used by AsyncTask's backup, not its SynchronousQueue primary.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_lbq_create_with_factory(
    core: i32, maximum: i32, keep_alive_ns: i64, factory: ThreadFactory,
    source:*const native_application_abi::Reference, failure: *mut *mut c_void) -> *const c_void {
    let queue = WorkQueue::Fixed(LinkedBlockingQueue::new());
    sdk_constructor::publish(Pool::new(core, maximum, keep_alive_ns, queue,
        Factory::Named { factory, source: source.as_ref().cloned() }), failure)
}
/// # Safety
/// Original nonfair SynchronousQueue constructor with a fresh-thread factory, owning factory
/// on every outcome. Only ordinary TPE Threads and nonblocking producer offers are admitted.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_direct_create_with_factory(
    core: i32, maximum: i32, keep_alive_ns: i64, factory: ThreadFactory,
    failure: *mut *mut c_void) -> *const c_void {
    let queue = WorkQueue::Direct(SynchronousQueue::new());
    sdk_constructor::publish(Pool::new(core, maximum, keep_alive_ns, queue,
        Factory::Named { factory, source: None }), failure)
}
/// # Safety
/// Borrows a live pool. InvalidKeepAlive is the original argument error; Thrown transfers
/// an interruptor failure after the setter's already-committed flag update and lock release.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_allow_core_timeout(pool: *const c_void, value: bool)
    -> CoreTimeoutOutcome {
    (*pool.cast::<Pool>()).allow_core_thread_timeout(value)
}
/// # Safety
/// pool borrows a live handle returned by fixed_create; the new reference must be released.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_retain(pool: *const c_void) {
    Arc::increment_strong_count(pool.cast::<Pool>());
}
/// # Safety
/// Consumes one owned pool reference, which must not be used after release.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_release(pool: *const c_void) {
    drop(Arc::from_raw(pool.cast::<Pool>()));
}
/// # Safety
/// Transfers one body reference. Callbacks must be thread-safe and non-unwinding; invoke
/// must support repeated/concurrent submissions and transfer any returned failure reference.
/// A nonnull original descriptor is borrowed only for this call and describes that same
/// Runnable allocation. Its independent code protects retain, toString and release RETURN;
/// source, when present, is the full enclosing root rather than that code lease.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_task_create(body: Run,
    source: *const native_application_abi::Reference,
    original:*const native_thread_pool_executor_abi::Object) -> native_thread_pool_executor_abi::OwnedTask {
    let original=original.as_ref().map(|original|native_thread_pool_executor_abi::Object {
        instance:original.instance.clone(),identity:original.identity,to_string:original.to_string,
        source:original.source.clone(),
    });
    Task::into_sdk(Arc::new(Task::Sdk { body, original, source: source.as_ref().cloned() }))
}

impl Task {
    fn into_sdk(task: Arc<Self>) -> native_thread_pool_executor_abi::OwnedTask {
        let object = Arc::into_raw(task).cast();
        unsafe {
            let reference = native_application_abi::Reference::from_raw_parts(
                object, retain_task, release_task);
            native_thread_pool_executor_abi::OwnedTask::from_owner(
                native_application_abi::SharedReference::from_owned(reference))
        }
    }
}

/// # Safety
/// The task is an owned reference issued by this executor.
// API: M:java.util.concurrent.ThreadPoolExecutor#execute(Runnable)
unsafe extern "C" fn retain_task(task: *const c_void) {
    Arc::increment_strong_count(task.cast::<Task>());
}
/// # Safety
/// Consumes one owned task reference; its final release may call the producer's release.
// API: M:java.util.concurrent.ThreadPoolExecutor#execute(Runnable)
unsafe extern "C" fn release_task(task: *const c_void) {
    drop(Arc::from_raw(task.cast::<Task>()));
}
/// # Safety
/// pool and task borrow live handles throughout this call; the caller owns any returned
/// Thrown failure and must release or transfer it at its original error boundary.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_execute(pool: *const c_void, task: *const c_void) -> Outcome {
    let pool = ManuallyDrop::new(Arc::from_raw(pool.cast::<Pool>()));
    let task = ManuallyDrop::new(Arc::from_raw(task.cast::<Task>()));
    pool.execute_runnable(&task)
}

impl Pool {
    unsafe fn execute_runnable(self: &Arc<Self>, task: &Arc<Task>) -> Outcome {
        let outcome = self.execute(task);
        #[cfg(native_core_shared_owners)]
        if matches!(&outcome,Outcome::Rejected) && matches!(task.as_ref(),
            Task::Future(_) | Task::Sdk { original:Some(_), .. }) {
            let failure=(|| {
                // AbortPolicy evaluates the actual task, then pool, then constructs
                // its exception. A successful String does not retain its producer.
                let text=task.object_to_string()?.unwrap_or_else(||"null".to_utf16_vec());
                let pool_text = self.object_to_string_utf16();
                let mut message="Task ".to_utf16_vec();
                message.extend(text);message.extend(" rejected from ".encode_utf16());message.extend(pool_text);
                Err::<(),_>(native_throwable_sdk::constructor_failure(
                    crate::native_throwable_sdk_owner::rejected_execution_exception(&message)))
            })().expect_err("original AbortPolicy always throws");
            return Outcome::Thrown(failure.into_future_completion().clone_failure());
        }
        outcome
    }
}

/// # Safety
/// pool borrows a live fixed_create handle throughout this call.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_queue_size(pool: *const c_void) -> i32 {
    (*pool.cast::<Pool>()).queue.size()
}
