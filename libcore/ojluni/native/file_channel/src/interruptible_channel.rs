/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 2000, 2018, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */

//! Original AbstractInterruptibleChannel closeLock, begin/end and interruptor transitions.
#![allow(missing_docs)]
use native_monitor_client::Monitor;
use native_thread_client::{Blocker, Failure, Thread};
use std::{ffi::c_void, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}};

/// Original implementation-close error, with its allocating owner's payload retained.
/// Only the IOException category is swallowed by the original interruptor callback.
pub struct CloseFailure { failure: Failure, io: bool }
unsafe impl Send for CloseFailure {}
unsafe impl Sync for CloseFailure {}
impl CloseFailure {
    /// # Safety
    /// A non-null failure payload must satisfy Thread's cross-thread ownership ABI; `io` must
    /// be true exactly for the original IOException branch, never policy/allocation failures.
    pub unsafe fn from_raw(failure: Failure, io: bool) -> Self {
        assert!(!failure.payload.is_null(), "a close failure must retain its original cause");
        Self { failure, io }
    }
    pub fn into_raw(mut self) -> Failure { std::mem::replace(&mut self.failure, Failure::success()) }
}
impl Drop for CloseFailure {
    fn drop(&mut self) {
        if !self.failure.payload.is_null() {
            unsafe { (self.failure.destroy.expect("failure destructor"))(self.failure.payload); }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum EndError { ClosedByInterrupt, AsynchronousClose }

/// The original channel-local synchronization, not a thread-state or descriptor owner.
/// `close_impl` is FileChannel's original implCloseChannel action; its own owner retains fd,
/// NativeThreadSet and parent stream. Reentrant close is gated before that action is invoked.
pub struct Channel {
    close_lock: Monitor,
    closed: AtomicBool,
    interrupted: Mutex<Option<Thread>>,
    close_impl: Box<dyn Fn() -> Result<(), CloseFailure> + Send + Sync>,
}
impl Channel {
    pub fn new(close_impl: impl Fn() -> Result<(), CloseFailure> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { close_lock: Monitor::new(), closed: AtomicBool::new(false),
            interrupted: Mutex::new(None), close_impl: Box::new(close_impl) })
    }
    pub fn is_open(&self) -> bool { !self.closed.load(Ordering::SeqCst) }
    pub fn close(&self) -> Result<(), CloseFailure> {
        let _guard = self.close_lock.enter();
        if self.closed.load(Ordering::SeqCst) { return Ok(()); }
        self.closed.store(true, Ordering::SeqCst);
        (self.close_impl)()
    }
    fn interrupt(&self, target: &Thread) -> Result<(), CloseFailure> {
        let _guard = self.close_lock.enter();
        if self.closed.load(Ordering::SeqCst) { return Ok(()); }
        self.closed.store(true, Ordering::SeqCst);
        *self.interrupted.lock().unwrap() = Some(target.clone());
        match (self.close_impl)() {
            Err(error) if error.io => Ok(()), // Original catch(IOException), not catch-all.
            result => result,
        }
    }
    pub fn begin(self: &Arc<Self>) -> Result<(), CloseFailure> {
        self.begin_with_keep_alive(None)
    }
    /// Preserve the concrete channel's parent reachability while Thread retains its interruptor.
    /// This is an object-reference lifetime, not a second blocker or an execution framework.
    pub fn begin_with_keep_alive(self: &Arc<Self>, keep_alive: Option<Box<dyn Send + Sync>>)
        -> Result<(), CloseFailure> {
        let current = Thread::current();
        // Channel identity itself is the original interruptor target. Retain it while installed
        // in Thread.blocker; no extra persistent self-cycle or local interruption flag exists.
        let context = Box::new(InterruptContext { channel: self.clone(), _keep_alive: keep_alive });
        let blocker = Blocker { context: Box::into_raw(context).cast(),
            invoke, release };
        unsafe { current.blocked_on(Some(blocker)); }
        if current.is_interrupted() { self.interrupt(&current)?; }
        Ok(())
    }
    pub fn end(&self, completed: bool) -> Result<(), EndError> {
        let current = Thread::current();
        unsafe { current.blocked_on(None); }
        {
            let mut interrupted = self.interrupted.lock().unwrap();
            if interrupted.as_ref().map(|t| t.as_ptr()) == Some(current.as_ptr()) {
                *interrupted = None;
                return Err(EndError::ClosedByInterrupt);
            }
        }
        if !completed && self.closed.load(Ordering::SeqCst) { return Err(EndError::AsynchronousClose); }
        Ok(())
    }
}
struct InterruptContext { channel: Arc<Channel>, _keep_alive: Option<Box<dyn Send + Sync>> }
unsafe extern "C" fn invoke(context: *mut c_void, target: *const c_void) -> Failure {
    let channel = &(*context.cast::<InterruptContext>()).channel;
    let target = Thread::acquire(target);
    match channel.interrupt(&target) {
        Ok(()) => Failure::success(),
        Err(error) => error.into_raw(),
    }
}
unsafe extern "C" fn release(context: *mut c_void) { drop(Box::from_raw(context.cast::<InterruptContext>())); }
