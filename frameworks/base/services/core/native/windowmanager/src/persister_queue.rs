// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/PersisterQueue.java
// Copyright (C) 2018 The Android Open Source Project

//! WMS's API-34 PersisterQueue path used by LetterboxConfigurationPersister.
//! The original LazyTaskWriterThread and its Object monitor own FIFO and write timing;
//! no Handler, executor, or additional worker is substituted for that Thread.

#[cfg(not(native_services_image))]
extern crate self as native_wm_persister_queue;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_handler_runtime::{uptime_millis, CallbackFailure};
use native_monitor_client::{Monitor, WaitError};
use native_thread_client::{Run, Thread, UncaughtFailure};
use std::any::Any;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

const INTER_WRITE_DELAY_MS: i64 = 500;
const PRE_TASK_DELAY_MS: i64 = 3_000;
const MAX_WRITE_QUEUE_LENGTH: usize = 6;
const FLUSH_QUEUE: i64 = -1;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}

/// Object-safe type view used only for the original typed `removeItems(predicate, clazz)`.
/// The blanket implementation retains each queue item's concrete allocation and identity.
pub trait PersisterQueueItemType: Any {
    /// Borrows the concrete item without cloning or changing queue ownership.
    fn as_any(&self) -> &dyn Any;
}
impl<T: Any> PersisterQueueItemType for T {
    fn as_any(&self) -> &dyn Any { self }
}

/// Original WriteQueueItem.process runs outside the PersisterQueue monitor.
pub trait WriteQueueItem: PersisterQueueItemType + Send + Sync {
    /// Runs the original item work outside the queue monitor.
    fn process(&self) -> Result<(), CallbackFailure>;
}

/// API-34 PersisterQueue.Listener, called on LazyTaskWriterThread before each item or wait.
pub trait PersisterQueueListener: Send + Sync {
    /// `queue_empty` is sampled before callbacks; listeners run in reverse registration order.
    /// An uncaught listener failure exits through the original Thread exception path.
    fn on_pre_process_item(&self, queue_empty: bool) -> Result<(), UncaughtFailure>;
}

struct Data {
    items: VecDeque<Arc<dyn WriteQueueItem>>,
    next_write_time: i64,
}

struct State {
    monitor: Monitor,
    data: Mutex<Data>,
    listeners: Mutex<Vec<Arc<dyn PersisterQueueListener>>>,
}

enum ProcessFailure {
    Wait(WaitError),
    Item(CallbackFailure),
}
impl From<WaitError> for ProcessFailure {
    fn from(error: WaitError) -> Self { Self::Wait(error) }
}

impl State {
    fn process_next_item(&self, thread: &Thread) -> Result<(), ProcessFailure> {
        let guard = self.monitor.enter();
        if lock(&self.data).next_write_time != FLUSH_QUEUE {
            lock(&self.data).next_write_time = uptime_millis() as i64 + INTER_WRITE_DELAY_MS;
        }
        let item = loop {
            let mut data = lock(&self.data);
            if let Some(item) = data.items.pop_front() {
                break item;
            }
            if data.next_write_time != 0 {
                data.next_write_time = 0;
                guard.notify_one(); // Wake a future flush waiter at the original idle edge.
            }
            drop(data);
            if thread.is_interrupted() { return Err(WaitError::Interrupted.into()); }
            guard.wait(0, 0)?;
        };
        let mut now = uptime_millis() as i64;
        loop {
            let deadline = lock(&self.data).next_write_time;
            if now >= deadline { break; }
            guard.wait(deadline - now, 0)?;
            now = uptime_millis() as i64;
        }
        drop(guard);
        item.process().map_err(|error| ProcessFailure::Item(error))
    }
}

/// One original PersisterQueue instance, including its one unstarted plain Java Thread.
pub struct PersisterQueue {
    state: Arc<State>,
    thread: Thread,
}

impl PersisterQueue {
    /// Constructs one unstarted original writer Thread and empty monitor queue.
    pub fn new() -> io::Result<Self> {
        let state = Arc::new(State { monitor: Monitor::new(),
            data: Mutex::new(Data { items: VecDeque::new(), next_write_time: 0 }),
            listeners: Mutex::new(Vec::new()) });
        let body = Run { context: Box::into_raw(Box::new(Arc::clone(&state))).cast(),
            invoke: run_writer, release: release_writer };
        let thread = match unsafe { Thread::create_named(
            &"LazyTaskWriterThread".to_utf16_vec(), 0, Some(body)) } {
            Ok(thread) => thread,
            Err(error) => {
                unsafe { release_writer(body.context); }
                return Err(io::Error::new(io::ErrorKind::Other,
                    format!("PersisterQueue Thread construction: {error:?}")));
            }
        };
        Ok(Self { state, thread })
    }

    /// Called only after LetterboxConfiguration's resource and DeviceConfig initialization.
    pub fn start_persisting(&self) -> io::Result<()> {
        let _guard = self.state.monitor.enter();
        if !self.thread.is_alive() {
            let result = unsafe { self.thread.start() };
            if result.code != 0 {
                return Err(io::Error::new(io::ErrorKind::Other, format!(
                    "PersisterQueue Thread.start: code={}, native_error={}",
                    result.code, result.native_error)));
            }
        }
        Ok(())
    }

    /// Same monitor, FIFO append, delay transition and Object.notify as API-34 addItem.
    pub fn add_item(&self, item: Arc<dyn WriteQueueItem>, flush: bool) {
        let guard = self.state.monitor.enter();
        let mut data = lock(&self.state.data);
        data.items.push_back(item);
        if flush || data.items.len() > MAX_WRITE_QUEUE_LENGTH {
            data.next_write_time = FLUSH_QUEUE;
        } else if data.next_write_time == 0 {
            data.next_write_time = uptime_millis() as i64 + PRE_TASK_DELAY_MS;
        }
        drop(data);
        guard.notify_one();
    }

    /// Same yieldIfQueueTooDeep decision. Yield after releasing the queue monitor.
    pub fn yield_if_queue_too_deep(&self) {
        let flushing = {
            let _guard = self.state.monitor.enter();
            lock(&self.state.data).next_write_time == FLUSH_QUEUE
        };
        if flushing {
            native_thread_client::yield_current();
        }
    }

    /// Original caller-side `synchronized (mPersisterQueue)` scope around a typed removal
    /// followed by a cleanup enqueue. Nested queue operations reenter this same monitor.
    pub fn with_monitor<R>(&self, operation: impl FnOnce(&Self) -> R) -> R {
        let _guard = self.state.monitor.enter();
        operation(self)
    }

    /// The existence check used by TaskPersister.findLastItem. The caller
    /// holds this same monitor while deciding whether to enqueue.
    pub fn contains_item<T: WriteQueueItem + 'static>(&self, predicate: impl FnMut(&T) -> bool) -> bool {
        self.find_last_item(predicate, |_| ()).is_some()
    }

    /// Original findLastItem, with the supplied operation borrowing the still-queued item.
    pub fn find_last_item<T: WriteQueueItem + 'static, R>(&self, mut predicate: impl FnMut(&T) -> bool,
        read: impl FnOnce(&T) -> R) -> Option<R> {
        let _guard = self.state.monitor.enter();
        lock(&self.state.data).items.iter().rev()
            .filter_map(|item| item.as_ref().as_any().downcast_ref::<T>())
            .find(|item| predicate(item))
            .map(read)
    }

    /// Original `removeItems(predicate, clazz)`: inspect matching concrete items in reverse
    /// queue order and remove all selected entries. It does not adjust write timing or notify.
    pub fn remove_items<T: WriteQueueItem + 'static>(&self, mut predicate: impl FnMut(&T) -> bool) {
        let _guard = self.state.monitor.enter();
        let mut data = lock(&self.state.data);
        let mut removed = Vec::new();
        for index in (0..data.items.len()).rev() {
            let selected = data.items[index].as_ref().as_any().downcast_ref::<T>()
                .map_or(false, &mut predicate);
            if selected {
                removed.push(data.items.remove(index).expect("selected queue item"));
            }
        }
        drop(data);
        // A removed Arc may release callbacks; do not run its finalizer under Rust's data lock.
        drop(removed);
    }

    /// AOSP accepts duplicate registrations and preserves their insertion order.
    pub fn add_listener(&self, listener: Arc<dyn PersisterQueueListener>) {
        lock(&self.state.listeners).push(listener);
    }

    /// Removes the first matching listener object, as ArrayList.remove(Object) does here.
    pub fn remove_listener(&self, listener: &Arc<dyn PersisterQueueListener>) -> bool {
        let mut listeners = lock(&self.state.listeners);
        if let Some(index) = listeners.iter().position(|entry| std::ptr::eq(
            Arc::as_ptr(entry) as *const (), Arc::as_ptr(listener) as *const ())) {
            listeners.remove(index);
            true
        } else {
            false
        }
    }
}

unsafe extern "C" fn release_writer(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<State>>()));
}

unsafe extern "C" fn run_writer(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
    let state = &*context.cast::<Arc<State>>();
    if let Err(error) = native_framework::native_process_priority::set_current_thread_priority(10) {
        return error.into_uncaught();
    }
    let thread = Thread::current();
    loop {
        let queue_empty = {
            let _guard = state.monitor.enter();
            lock(&state.data).items.is_empty()
        };
        // Java's Listener loop runs outside PersisterQueue's monitor, in reverse order.
        // Retain callbacks for the duration of delivery without holding a Rust list lock.
        let listeners = lock(&state.listeners).clone();
        for listener in listeners.iter().rev() {
            if let Err(failure) = listener.on_pre_process_item(queue_empty) {
                return failure;
            }
        }
        match state.process_next_item(&thread) {
            Ok(()) => {}
            Err(ProcessFailure::Wait(WaitError::Interrupted)) => {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "PersisterQueue",
                    "Persister thread is exiting. Should never happen in prod, but it's OK in tests.");
                return UncaughtFailure::success();
            }
            Err(ProcessFailure::Item(error)) => {
                if let Some(original) = error.uncaught() { return original; }
                return error.into_future_completion().clone_failure();
            }
            Err(ProcessFailure::Wait(error)) => {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "PersisterQueue",
                    &format!("Unexpected monitor wait failure: {error}"));
                std::process::abort();
            }
        }
    }
}
