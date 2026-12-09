/*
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

/*
 * This file is available under and governed by the GNU General Public
 * License version 2 only, as published by the Free Software Foundation.
 * However, the following notice accompanied the original version of this
 * file:
 *
 * Written by Doug Lea with assistance from members of JCP JSR-166
 * Expert Group and released to the public domain, as explained at
 * http://creativecommons.org/publicdomain/zero/1.0/
 */
//! ReentrantLock.NonfairSync and its ConditionObjects over the original AQS owner.
#![deny(unsafe_op_in_unsafe_fn)]

#[cfg(native_core_oj_image)]
use crate::native_aqs_exclusive::{Condition as AqsCondition, Exclusive};
#[cfg(not(native_core_oj_image))]
use native_aqs_exclusive::{Condition as AqsCondition, Exclusive};
use native_thread_client::{interrupted, Thread, UncaughtFailure};
use std::{marker::PhantomData, rc::Rc, sync::Arc};

/// The only exceptional result of the selected original nonfair lock() entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockError {
    /// Original Error("Maximum lock count exceeded"); the hold count remains unchanged.
    MaximumLockCountExceeded,
}
/// Exceptional results of the original interruptible lock entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterruptibleLockError {
    /// InterruptedException; interrupt status was consumed and no hold acquired.
    Interrupted,
    /// Error("Maximum lock count exceeded"); existing holds remain unchanged.
    MaximumLockCountExceeded,
}
/// Original ConditionObject checks and interrupt outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionError {
    /// Caller does not own the condition's lock.
    IllegalMonitorState,
    /// Interrupt status consumed; if waiting began, the saved holds have been reacquired.
    Interrupted,
}
/// Original timed-wait exception, including its AQS throw-site capture and readout.
pub struct TimedWaitError(Option<UncaughtFailure>);
impl TimedWaitError {
    /// Transfers the original exception to its caller's error boundary.
    pub fn into_uncaught(mut self) -> UncaughtFailure {
        self.0.take().expect("original timed-wait exception")
    }
}
impl Drop for TimedWaitError {
    fn drop(&mut self) {
        if let Some(error) = self.0.take() {
            // The AQS exception owns one payload with its paired release operation.
            unsafe {
                error.error.destroy.expect("original timed-wait exception release")(
                    error.error.payload,
                );
            }
        }
    }
}
struct NonfairSync {
    aqs: Exclusive,
}
impl NonfairSync {
    fn initial_try_lock(&self) -> Result<bool, LockError> {
        let current = Thread::current();
        if self.aqs.compare_state(0, 1) {
            self.aqs.set_owner(Some(current));
            return Ok(true);
        }
        if self.aqs.is_owner(&current) {
            let count = self.aqs.state().wrapping_add(1);
            if count < 0 {
                return Err(LockError::MaximumLockCountExceeded);
            }
            self.aqs.set_state(count);
            return Ok(true);
        }
        Ok(false)
    }
    fn try_acquire(&self, count: i32) -> bool {
        if self.aqs.state() == 0 && self.aqs.compare_state(0, count) {
            self.aqs.set_owner(Some(Thread::current()));
            true
        } else {
            false
        }
    }
    fn try_release(&self, releases: i32) -> Result<bool, i32> {
        let current = Thread::current();
        let count = self.aqs.state().wrapping_sub(releases);
        if !self.aqs.is_owner(&current) { return Err(2); }
        let free = count == 0;
        if free { self.aqs.set_owner(None); }
        self.aqs.set_state(count);
        Ok(free)
    }
}

/// A retained reference to the original shared NonfairSync instance.
#[derive(Clone)]
pub struct ReentrantLock(Arc<NonfairSync>);

impl Default for ReentrantLock {
    fn default() -> Self {
        Self::new()
    }
}

impl ReentrantLock {
    /// Original default constructor, equivalent to ReentrantLock(false).
    pub fn new() -> Self {
        Self(Arc::new(NonfairSync { aqs: Exclusive::new() }))
    }

    /// Acquire uninterruptibly, restoring any interrupt consumed while queued.
    pub fn lock(&self) -> Result<Guard<'_>, LockError> {
        if !self.0.initial_try_lock()? {
            self.0.aqs.acquire(|| self.0.try_acquire(1));
        }
        Ok(Guard { lock: self, not_send: PhantomData })
    }

    /// Acquire interruptibly. Initial interruption takes precedence over reentry.
    pub fn lock_interruptibly(&self) -> Result<Guard<'_>, InterruptibleLockError> {
        if interrupted() {
            return Err(InterruptibleLockError::Interrupted);
        }
        let acquired = self.0.initial_try_lock()
            .map_err(|LockError::MaximumLockCountExceeded| {
                InterruptibleLockError::MaximumLockCountExceeded
            })?;
        if !acquired && !self.0.aqs.acquire_interruptibly(|| self.0.try_acquire(1)) {
            return Err(InterruptibleLockError::Interrupted);
        }
        Ok(Guard { lock: self, not_send: PhantomData })
    }

    /// Original newCondition; the condition retains this same Sync.
    pub fn new_condition(&self) -> Condition {
        Condition(Arc::new(OwnedCondition {
            sync: self.0.clone(),
            condition: AqsCondition::default(),
        }))
    }
}

/// One hold, released on this same Thread at the caller's finally boundary.
pub struct Guard<'a> {
    lock: &'a ReentrantLock,
    not_send: PhantomData<Rc<()>>,
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        let sync = &self.lock.0;
        sync.aqs.release(|| sync.try_release(1)).expect("same Thread owns the hold");
    }
}

struct OwnedCondition {
    sync: Arc<NonfairSync>,
    condition: AqsCondition,
}

/// The original ConditionObject and its associated lock owner.
#[derive(Clone)]
pub struct Condition(Arc<OwnedCondition>);

impl Condition {
    /// Wait interruptibly, releasing and then restoring all reentrant holds.
    /// # Safety
    /// The current thread must be an ordinary thread. ForkJoin workers require pool compensation.
    pub unsafe fn await_ordinary(&self) -> Result<(), ConditionError> {
        let owner = &self.0;
        match owner.condition.await_ordinary(&owner.sync.aqs,
            |count| owner.sync.try_release(count), |count| owner.sync.try_acquire(count)) {
            0 => Ok(()),
            2 => Err(ConditionError::IllegalMonitorState),
            3 => Err(ConditionError::Interrupted),
            _ => unreachable!("ConditionObject outcome"),
        }
    }

    /// Original awaitNanos retains the AQS exception and reacquires the saved holds before
    /// reporting a timeout or interruption that occurred during the wait.
    pub fn await_nanos(&self, nanos: i64) -> Result<i64, TimedWaitError> {
        let owner = &self.0;
        owner.condition.await_nanos(&owner.sync.aqs, nanos,
            |count| owner.sync.try_release(count), |count| owner.sync.try_acquire(count))
            .map_err(|failure| TimedWaitError(Some(failure)))
    }

    /// Signal one oldest eligible waiter while retaining the caller's hold.
    pub fn signal(&self) -> Result<(), ConditionError> {
        self.check_owner()?;
        self.0.condition.signal(&self.0.sync.aqs);
        Ok(())
    }

    /// Transfer all eligible waiters while retaining the caller's hold.
    pub fn signal_all(&self) -> Result<(), ConditionError> {
        self.check_owner()?;
        self.0.condition.signal_all(&self.0.sync.aqs);
        Ok(())
    }

    fn check_owner(&self) -> Result<(), ConditionError> {
        if self.0.sync.aqs.is_owner(&Thread::current()) {
            Ok(())
        } else {
            Err(ConditionError::IllegalMonitorState)
        }
    }
}
