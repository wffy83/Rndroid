/*
 * Copyright (C) 2011 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

//! Thin ownership adapter for original ART peer/monitor operations, not a second runtime.
use std::{ffi::c_void, marker::PhantomData, ptr::NonNull, rc::Rc, sync::Arc};

extern "C" {
    fn native_monitor_create() -> *mut c_void;
    fn native_monitor_destroy(monitor: *mut c_void);
    fn native_monitor_enter(monitor: *mut c_void);
    fn native_monitor_exit(monitor: *mut c_void) -> i32;
    fn native_monitor_is_held_by_current_thread(monitor: *mut c_void) -> bool;
    fn native_monitor_wait(monitor: *mut c_void, millis: i64, nanos: i32) -> i32;
    fn native_monitor_notify(monitor: *mut c_void, all: i32) -> i32;
}

struct NativeMonitor(NonNull<c_void>);
/// Owned native monitor; state and wait queues live in the shared C++ owner.
pub struct Monitor(Arc<NativeMonitor>);
// Native monitor serializes ownership and its intrusive waiting list. No Rust data is borrowed
// by this adapter; its caller must not hold exclusive Rust references across wait or reentry.
unsafe impl Send for NativeMonitor {}
unsafe impl Sync for NativeMonitor {}

/// One recursive acquisition, restricted to the acquiring OS thread.
pub struct Guard<'a> {
    // Retain the allocation even if a caller forgets its guard; never destroy a held mutex.
    monitor: Arc<NativeMonitor>,
    _borrow: PhantomData<&'a Monitor>,
    // A monitor acquisition and every wait/exit must stay on the acquiring OS thread.
    _not_send: PhantomData<Rc<()>>,
}

#[derive(Debug, PartialEq, Eq)]
/// Observable errors returned by the native monitor wait operation.
pub enum WaitError {
    /// Interrupt was consumed and cleared before reacquiring the monitor.
    Interrupted,
    /// Milliseconds were negative or nanoseconds outside 0..=999999.
    InvalidTimeout,
}

impl std::fmt::Display for WaitError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Interrupted => "thread interrupted during monitor wait",
            Self::InvalidTimeout => "invalid monitor wait timeout",
        })
    }
}
impl std::error::Error for WaitError {}

impl Monitor {
    /// Allocates an unowned monitor without starting a thread.
    pub fn new() -> Self {
        Self(Arc::new(NativeMonitor(NonNull::new(unsafe { native_monitor_create() })
            .expect("native monitor allocation"))))
    }
    /// Same-owner projection, borrowed while this Monitor lives. No ownership transfers.
    /// Used by the existing StringWriter constructor to expose its object's monitor, not
    /// its independent StringBuffer storage lock, to the same-platform PrintWriter caller.
    pub fn borrowed_native_handle(&self) -> *mut c_void { self.0.0.as_ptr() }
    /// Acquires the monitor, or adds a recursive acquisition for its current owner.
    pub fn enter(&self) -> Guard<'_> {
        unsafe { native_monitor_enter(self.0.0.as_ptr()); }
        Guard { monitor: self.0.clone(), _borrow: PhantomData, _not_send: PhantomData }
    }
    /// Original Thread.holdsLock fact for this SAME object monitor. Reads only
    /// its original owner; does not create/attach a Thread or acquire the lock.
    /// An unattached current thread and an unowned monitor both return false.
    pub fn is_held_by_current_thread(&self) -> bool {
        unsafe { native_monitor_is_held_by_current_thread(self.0.0.as_ptr()) }
    }
}
impl Default for Monitor { fn default() -> Self { Self::new() } }
impl Drop for NativeMonitor {
    fn drop(&mut self) { unsafe { native_monitor_destroy(self.0.as_ptr()); } }
}
impl Guard<'_> {
    /// Waits with complete recursive acquisition restored on return, including interruption.
    pub fn wait(&self, millis: i64, nanos: i32) -> Result<(), WaitError> {
        match unsafe { native_monitor_wait(self.monitor.0.as_ptr(), millis, nanos) } {
            0 => Ok(()),
            1 => Err(WaitError::Interrupted),
            3 => Err(WaitError::InvalidTimeout),
            _ => panic!("native monitor guard lost ownership"),
        }
    }
    /// Original Object.notify: moves one waiter using the shared owner's existing wait set.
    pub fn notify_one(&self) {
        assert_eq!(unsafe { native_monitor_notify(self.monitor.0.as_ptr(), 0) }, 0);
    }
    /// Moves all waiting threads to the notified list; unlocks perform the actual wakes.
    pub fn notify_all(&self) {
        assert_eq!(unsafe { native_monitor_notify(self.monitor.0.as_ptr(), 1) }, 0);
    }
}
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        assert_eq!(unsafe { native_monitor_exit(self.monitor.0.as_ptr()) }, 0);
    }
}
