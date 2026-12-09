// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/TimedRemoteCaller.java
//   Copyright (C) 2013 The Android Open Source Project

//! Complete android.util.TimedRemoteCaller.java from Android 14.
//!
//! The original helper owns only call sequencing, pending results and waiting;
//! its consumer still owns the remote endpoint, callback and Binder invocation.
//! There is no callback or remote call while this helper's data lock is held.
//! Java's ignored InterruptedException/Thread interrupt-bit protocol retires
//! with the VM; native waits recheck the same state after every wake and keep
//! the original uptime timeout. No task cancellation or execution thread is added.

use native_handler_runtime::CallbackFailure;
use crate::native_sparse_array::SparseArray;
use crate::native_sparse_int_array::SparseIntArray;
use std::fmt;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// The original default timeout, in Android uptime milliseconds.
pub const DEFAULT_CALL_TIMEOUT_MILLIS: i64 = 5000;

/// Native errors from waiting, retaining the original timeout sequence/message
/// and any canonical sparse-array failure without a Java exception class shell.
#[derive(Debug)]
pub enum Error {
    /// The call had no received result when its timeout expired.
    Timeout {
        /// The same sequence ID named by the original TimeoutException message.
        sequence: i32,
    },
    /// A failure from the original sparse-array owner, at the same operation.
    Failure(CallbackFailure),
}

impl fmt::Display for Error {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout { sequence } => write!(output, "No response for sequence: {sequence}"),
            Self::Failure(failure) => failure.fmt(output),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Timeout { .. } => None,
            Self::Failure(failure) => Some(failure),
        }
    }
}

impl From<CallbackFailure> for Error {
    fn from(failure: CallbackFailure) -> Self {
        Self::Failure(failure)
    }
}

/// State protected by the original single mLock exclusion domain.
///
/// Holding table:
/// - awaited / owned SparseIntArray / sequence IDs whose callbacks are pending /
///   accepted callback, timeout, or final caller release.
/// - received / owned SparseArray of SAME nullable Arc result handles / results
///   accepted before get_result_timed consumes them / consumption, replacement
///   after sequence wrap, or final caller release.
struct Calls<T> {
    awaited: SparseIntArray,
    received: SparseArray<Arc<T>>,
    sequence_counter: i32,
}

/// Matches asynchronous one-way results to synchronous callers by sequence.
/// Consumers compose this helper rather than inheriting a Java abstract class.
///
/// Holding table:
/// - calls / owned Mutex<Calls<T>> / same original pending/received/sequence
///   exclusion domain / final borrowed operation and caller release.
/// - changed / owned Condvar / publication of the received-result predicate /
///   final borrowed operation and caller release.
///
/// Arc retains the actual result without cloning its payload or invoking user
/// code under a lock. Null is a received mapping distinct from a missing key.
/// Incoming and replaced results retire outside the data lock, including ignored
/// late replies and allocation failures. Consumed results escape as independent
/// strong holds; final caller release drops any unconsumed results. This replaces
/// Java's later GC release, without changing component lifecycle or keeping a
/// callback, consumer, endpoint or additional owner graph in this helper.
pub struct TimedRemoteCaller<T> {
    calls: Mutex<Calls<T>>,
    call_timeout_millis: i64,
    changed: Condvar,
}

impl<T> TimedRemoteCaller<T> {
    /// Creates the original two capacity-one arrays in their original order.
    pub fn new(call_timeout_millis: i64) -> Result<Self, CallbackFailure> {
        let awaited = SparseIntArray::with_capacity(1)?;
        let received = SparseArray::try_with_capacity(1)?;
        Ok(Self {
            calls: Mutex::new(Calls {
                awaited,
                received,
                sequence_counter: 0,
            }),
            call_timeout_millis,
            changed: Condvar::new(),
        })
    }

    /// Reserves a sequence before the consumer invokes its remote method.
    /// Increment wraps as Java int does; only still-awaited IDs are skipped.
    /// An unconsumed received result does not reserve an ID in the original.
    pub fn on_before_remote_call(&self) -> Result<i32, CallbackFailure> {
        let mut calls = self.calls.lock().unwrap_or_else(|error| error.into_inner());
        let sequence = loop {
            let sequence = calls.sequence_counter;
            calls.sequence_counter = calls.sequence_counter.wrapping_add(1);
            if calls.awaited.get_default(sequence) == 0 {
                break sequence;
            }
        };
        calls.awaited.put(sequence, 1)?;
        Ok(sequence)
    }

    /// Accepts the first callback for an awaited ID, including a null result.
    /// A synchronous callback before get_result_timed is retained. Late and
    /// duplicate callbacks are ignored without waking waiters. The awaited ID
    /// is removed before storing the result, preserving a failed put's prefix.
    pub fn on_remote_method_result(
        &self,
        result: Option<Arc<T>>,
        sequence: i32,
    ) -> Result<(), CallbackFailure> {
        let retired = {
            let mut calls = self.calls.lock().unwrap_or_else(|error| error.into_inner());
            if calls.awaited.get_default(sequence) == 0 {
                return Ok(());
            }
            calls.awaited.delete(sequence)?;
            // Keep the incoming handle outside the guard even if put fails.
            let retired = calls.received.put_nullable(sequence, result.clone())?;
            self.changed.notify_all();
            retired
        };
        drop(retired);
        Ok(())
    }

    /// Waits from this method's entry, rather than from sequence reservation.
    /// A received result wins over timeout, even for zero or negative timeouts.
    /// The original uptime clock and wrapping Java long subtraction determine
    /// every remaining wait, including after notifications and spurious wakes.
    pub fn get_result_timed(&self, sequence: i32) -> Result<Option<Arc<T>>, Error> {
        let start_millis = native_handler_runtime::uptime_millis() as i64;
        loop {
            let mut calls = self.calls.lock().unwrap_or_else(|error| error.into_inner());
            if calls.received.index_of_key(sequence) >= 0 {
                return Ok(calls.received.remove_return_old(sequence));
            }
            let elapsed_millis =
                (native_handler_runtime::uptime_millis() as i64).wrapping_sub(start_millis);
            let wait_millis = self.call_timeout_millis.wrapping_sub(elapsed_millis);
            if wait_millis <= 0 {
                calls.awaited.delete(sequence)?;
                return Err(Error::Timeout { sequence });
            }
            // Condvar releases this same predicate lock atomically. End the
            // reacquired guard before the next iteration, as the Java loop does.
            drop(
                self.changed
                    .wait_timeout(calls, Duration::from_millis(wait_millis as u64))
                    .unwrap_or_else(|error| error.into_inner()),
            );
        }
    }
}
