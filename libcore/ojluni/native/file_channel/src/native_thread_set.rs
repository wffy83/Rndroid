/*
 * Copyright (c) 2002, 2012, Oracle and/or its affiliates. All rights reserved.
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

//! Native form of sun.nio.ch.NativeThreadSet. Original signal initialization belongs to
//! Launcher before preload/fork; constructing a channel must not reinstall that process handler.

#[cfg(not(native_framework_libcore))]
extern crate self as native_file_channel_threads;

use native_monitor_client::{Monitor, WaitError};
use native_thread_client::Thread;
use std::{cell::UnsafeCell, collections::TryReserveError, marker::PhantomData, rc::Rc};

mod interruptible_channel;
pub use interruptible_channel::{Channel, CloseFailure, EndError};
pub mod file_dispatcher;
pub mod mapping_native;

extern "C" {
    fn native_nio_thread_current() -> i64;
    fn native_nio_thread_signal(thread: i64, error: *mut i32) -> i32;
}

struct State { elements: Vec<i64>, used: usize, waiting_to_empty: bool }
/// FileChannel's per-instance set of live in-flight pthread operations.
pub struct NativeThreadSet { monitor: Monitor, state: UnsafeCell<State> }
// Every State access is under the original instance monitor; no reference crosses a wait.
unsafe impl Send for NativeThreadSet {}
unsafe impl Sync for NativeThreadSet {}

// The operation stays on the registering pthread and removes its slot before that thread exits.
// This implements the original caller's try/finally remove, including error unwinding.
struct Registration<'a> {
    set: &'a NativeThreadSet,
    index: usize,
    _not_send: PhantomData<Rc<()>>,
}

impl NativeThreadSet {
    /// Creates the original FileChannelImpl two-slot operation set.
    pub fn new() -> Self {
        // FileChannelImpl's actual constructor uses NativeThreadSet(2).
        Self { monitor: Monitor::new(), state: UnsafeCell::new(State {
            elements: vec![0; 2], used: 0, waiting_to_empty: false,
        }) }
    }

    /// Registers the current pthread for the closure and removes it on return or unwind.
    /// The private removal guard cannot be forgotten by callers to leave a stale pthread handle.
    pub fn with_registration<T>(&self, operation: impl FnOnce() -> T) -> Result<T, TryReserveError> {
        let _registration = self.register()?;
        Ok(operation())
    }

    fn register(&self) -> Result<Registration<'_>, TryReserveError> {
        let thread = unsafe { native_nio_thread_current() };
        let thread = if thread == 0 { -1 } else { thread };
        let _guard = self.monitor.enter();
        let state = unsafe { &mut *self.state.get() };
        let mut start = 0;
        if state.used >= state.elements.len() {
            let old = state.elements.len();
            state.elements.try_reserve_exact(old)?;
            state.elements.resize(old * 2, 0);
            start = old;
        }
        let index = (start..state.elements.len()).find(|&i| state.elements[i] == 0)
            .expect("NativeThreadSet free slot after growth");
        state.elements[index] = thread;
        state.used += 1;
        Ok(Registration { set: self, index, _not_send: PhantomData })
    }

    /// Signals in-flight operations and waits until all have removed their registrations.
    /// Original errno-based signal errors propagate immediately. Monitor interruptions are
    /// consumed here and restored only after the set has drained.
    pub fn signal_and_wait(&self) -> Result<(), i32> {
        let guard = self.monitor.enter();
        let mut interrupted = false;
        loop {
            {
                let state = unsafe { &mut *self.state.get() };
                if state.used == 0 { break; }
                let mut remaining = state.used;
                for &thread in &state.elements {
                    if thread == 0 { continue; }
                    if thread != -1 {
                        let mut error = 0;
                        if unsafe { native_nio_thread_signal(thread, &mut error) } != 0 {
                            return Err(error);
                        }
                    }
                    remaining -= 1;
                    if remaining == 0 { break; }
                }
                state.waiting_to_empty = true;
            }
            // Never retain an &mut State while the native wait releases this instance monitor.
            let result = guard.wait(50, 0);
            unsafe { (*self.state.get()).waiting_to_empty = false; }
            match result {
                Ok(()) => {},
                Err(WaitError::Interrupted) => interrupted = true,
                Err(WaitError::InvalidTimeout) => unreachable!("constant 50ms timeout"),
            }
        }
        if interrupted {
            // Exact Thread.currentThread().interrupt() branch never invokes a blocker.
            let result = Thread::current().interrupt();
            assert!(result.payload.is_null());
        }
        Ok(())
    }

    fn remove(&self, index: usize) {
        let guard = self.monitor.enter();
        let state = unsafe { &mut *self.state.get() };
        state.elements[index] = 0;
        state.used -= 1;
        if state.used == 0 && state.waiting_to_empty { guard.notify_all(); }
    }
}
impl Default for NativeThreadSet { fn default() -> Self { Self::new() } }
impl Drop for Registration<'_> { fn drop(&mut self) { self.set.remove(self.index); } }
