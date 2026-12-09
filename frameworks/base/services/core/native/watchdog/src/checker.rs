// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/Watchdog.java
// Copyright (C) 2008 The Android Open Source Project

//! Original Watchdog.HandlerChecker. All Android state uses the enclosing Watchdog mLock;
//! storage Mutex borrows never span a monitor, queue operation, logging or WTF callback.
use super::{lock, Monitor};
use native_framework::native_handler_runtime::{uptime_millis, CallbackFailure, CallbackToken, Handler,
    HandlerError, MessageOptions, TypedEventDispatcher};
use native_monitor_client::Monitor as OwnerLock;
use std::sync::{Arc, Mutex};

/// Original ordered Watchdog completion states.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Completion {
    /// Handler and all monitors returned.
    Completed,
    /// In flight, before half its own configured timeout.
    Waiting,
    /// In flight, at least half but less than its full timeout.
    WaitedHalf,
    /// In flight for at least its full timeout.
    Overdue,
}

struct State {
    monitors: Vec<Arc<dyn Monitor>>,
    monitor_queue: Vec<Arc<dyn Monitor>>,
    wait_max_millis: i64,
    completed: bool,
    current_monitor: Option<Arc<dyn Monitor>>,
    start_time_millis: i64,
    pause_count: i32,
}

pub(in crate::native_watchdog) struct HandlerChecker {
    owner_lock: Arc<OwnerLock>,
    handler: Handler,
    name: String,
    runnable: CallbackToken,
    state: Mutex<State>,
}

struct CheckDispatcher;
impl TypedEventDispatcher<Arc<HandlerChecker>> for CheckDispatcher {
    fn dispatch(&self, checker: Arc<HandlerChecker>) {
        self.try_dispatch(checker).expect("Watchdog monitor callback failed");
    }
    fn try_dispatch(&self, checker: Arc<HandlerChecker>) -> Result<(), CallbackFailure> {
        checker.run()
    }
}

impl HandlerChecker {
    pub(in crate::native_watchdog) fn new(owner_lock: Arc<OwnerLock>, handler: Handler, name: &str) -> Arc<Self> {
        Arc::new(Self { owner_lock, handler, name: name.to_owned(), runnable: CallbackToken::new(),
            state: Mutex::new(State { monitors: Vec::new(), monitor_queue: Vec::new(),
                wait_max_millis: 0, completed: true, current_monitor: None,
                start_time_millis: 0, pause_count: 0 }) })
    }

    pub(in crate::native_watchdog) fn add_monitor(&self, monitor: Arc<dyn Monitor>) {
        let _guard = self.owner_lock.enter();
        lock(&self.state).monitor_queue.push(monitor);
    }

    pub(in crate::native_watchdog) fn schedule(self: &Arc<Self>, timeout_millis: i64) -> Result<(), CallbackFailure> {
        let _guard = self.owner_lock.enter();
        let no_monitors = {
            let mut state = lock(&self.state);
            state.wait_max_millis = timeout_millis;
            if state.completed {
                let additions = std::mem::take(&mut state.monitor_queue);
                state.monitors.extend(additions);
            }
            state.monitors.is_empty()
        };
        // Preserve the original short circuit: polling is not a substitute for executing monitors.
        let polling = no_monitors && self.handler.queue().is_polling();
        {
            let mut state = lock(&self.state);
            if polling || state.pause_count > 0 {
                state.completed = true;
                return Ok(());
            }
            if !state.completed { return Ok(()); }
            state.completed = false;
            state.current_monitor = None;
        }
        lock(&self.state).start_time_millis = uptime_millis() as i64;
        let options = MessageOptions { callback_token: Some(self.runnable), ..MessageOptions::default() };
        match self.handler.typed(Arc::new(CheckDispatcher)).send_at_front(self.clone(), options) {
            // AOSP ignores postAtFrontOfQueue(false); do not mark a dead queue healthy or retry.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::native_watchdog) fn completion(&self) -> Completion {
        let _guard = self.owner_lock.enter();
        let (completed, start, max) = {
            let state = lock(&self.state);
            (state.completed, state.start_time_millis, state.wait_max_millis)
        };
        if completed { return Completion::Completed; }
        let latency = (uptime_millis() as i64).wrapping_sub(start);
        if latency < max / 2 { Completion::Waiting }
        else if latency < max { Completion::WaitedHalf }
        else { Completion::Overdue }
    }

    pub(in crate::native_watchdog) fn on_current_thread(&self) -> bool { self.handler.is_current_thread() }

    pub(in crate::native_watchdog) fn describe_blocked_state(&self) -> String {
        let _guard = self.owner_lock.enter();
        let (current, start) = {
            let state = lock(&self.state);
            (state.current_monitor.clone(), state.start_time_millis)
        };
        let latency_seconds = (uptime_millis() as i64).wrapping_sub(start) / 1000;
        let thread = self.handler.queue().thread_name();
        match current {
            Some(monitor) => format!("Blocked in monitor {} on {} ({thread}) for {latency_seconds}s",
                monitor.name(), self.name),
            // Keep AOSP's prefix + " on " concatenation, including its repeated "on".
            None => format!("Blocked in handler on  on {} ({thread}) for {latency_seconds}s", self.name),
        }
    }

    fn run(&self) -> Result<(), CallbackFailure> {
        let count = lock(&self.state).monitors.len();
        for index in 0..count {
            let monitor = {
                let _guard = self.owner_lock.enter();
                let mut state = lock(&self.state);
                let monitor = state.monitors[index].clone();
                state.current_monitor = Some(monitor.clone());
                monitor
            };
            monitor.monitor()?;
        }
        let _guard = self.owner_lock.enter();
        let mut state = lock(&self.state);
        state.completed = true;
        state.current_monitor = None;
        Ok(())
    }

    pub(in crate::native_watchdog) fn pause(&self, reason: &str) {
        let _guard = self.owner_lock.enter();
        let count = {
            let mut state = lock(&self.state);
            state.pause_count = state.pause_count.wrapping_add(1);
            state.completed = true;
            state.pause_count
        };
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "Watchdog",
            &format!("Pausing HandlerChecker: {} for reason: {reason}. Pause count: {count}", self.name));
    }

    pub(in crate::native_watchdog) fn resume(&self, reason: &str) {
        let _guard = self.owner_lock.enter();
        let count = {
            let mut state = lock(&self.state);
            if state.pause_count > 0 {
                state.pause_count -= 1;
                Some(state.pause_count)
            } else { None }
        };
        if let Some(count) = count {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "Watchdog",
                &format!("Resuming HandlerChecker: {} for reason: {reason}. Pause count: {count}", self.name));
        } else {
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "Watchdog",
                &format!("Already resumed HandlerChecker: {}", self.name), None);
        }
    }
}
