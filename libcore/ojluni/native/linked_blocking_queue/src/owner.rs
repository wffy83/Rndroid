// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/*
 * Written by Doug Lea with assistance from members of JCP JSR-166
 * Expert Group and released to the public domain, as explained at
 * http://creativecommons.org/publicdomain/zero/1.0/
 */
//! Default-capacity LinkedBlockingQueue over the original putLock and takeLock.
#![deny(unsafe_op_in_unsafe_fn)]

#[cfg(native_core_oj_image)]
use crate::native_reentrant_lock::{Condition, ConditionError, InterruptibleLockError, ReentrantLock};
#[cfg(not(native_core_oj_image))]
use native_reentrant_lock::{Condition, ConditionError, InterruptibleLockError, ReentrantLock};
use std::{
    cell::UnsafeCell,
    collections::TryReserveError,
    ptr,
    sync::{Arc, atomic::{AtomicI32, AtomicPtr, Ordering}},
};

/// Original default-capacity offer failures.
#[derive(Debug)]
pub enum OfferError<T> {
    /// Default capacity Integer.MAX_VALUE has been reached.
    Full(T),
    /// Original lock-count Error; no element was admitted.
    MaximumLockCountExceeded(T),
}
/// Observable failures of the original interruptible take.
#[derive(Debug, PartialEq, Eq)]
pub enum TakeError {
    /// Consumed interruption; no element was removed.
    Interrupted,
    /// Original lock-count Error; no element was removed.
    MaximumLockCountExceeded,
}
/// drainTo leaves an already-transferred prefix in the caller's collection even on failure.
#[derive(Debug)]
pub enum DrainError {
    /// Allocation for collection.add failed; the current element remains queued.
    Allocation(TryReserveError),
    /// Original lock-count Error; collection and queue unchanged.
    MaximumLockCountExceeded,
}

struct Node<T> {
    item: UnsafeCell<Option<T>>,
    next: AtomicPtr<Node<T>>,
}

impl<T> Node<T> {
    fn new(item: Option<T>) -> Self {
        Self { item: UnsafeCell::new(item), next: AtomicPtr::new(ptr::null_mut()) }
    }
}

struct Queue<T> {
    count: AtomicI32,
    head: UnsafeCell<*mut Node<T>>,
    last: UnsafeCell<*mut Node<T>>,
    take_lock: ReentrantLock,
    not_empty: Condition,
    put_lock: ReentrantLock,
    not_full: Condition,
}

// The take lock protects head and queued items. The put lock protects last.
// count publishes enqueues. A nonempty take's old dummy cannot be the tail.
// No node or element reference escapes these locks, and T can transfer between threads.
unsafe impl<T: Send> Send for Queue<T> {}
unsafe impl<T: Send> Sync for Queue<T> {}

impl<T> Queue<T> {
    // Called under takeLock while count guarantees another node.
    unsafe fn dequeue(&self) -> T {
        unsafe {
            let old_head = *self.head.get();
            let first = (*old_head).next.load(Ordering::SeqCst);
            *self.head.get() = first;
            let item = (*(*first).item.get()).take().expect("non-dummy item");
            // No iterator can retain the detached dummy.
            drop(Box::from_raw(old_head));
            item
        }
    }

    fn signal_not_empty(&self) {
        let _guard = self.take_lock.lock().expect("signalNotEmpty has no prior hold");
        self.not_empty.signal().expect("original takeLock held");
    }

    fn signal_not_full(&self) {
        let _guard = self.put_lock.lock().expect("signalNotFull has no prior hold");
        self.not_full.signal().expect("original putLock held");
    }
}

impl<T> Drop for Queue<T> {
    fn drop(&mut self) {
        // The last queue reference owns the remaining chain, including the dummy.
        let mut node = *self.head.get_mut();
        while !node.is_null() {
            // No operation can borrow a node after the last Arc is dropped.
            let owned = unsafe { Box::from_raw(node) };
            node = owned.next.load(Ordering::Relaxed);
        }
    }
}

/// One retained reference to a default-capacity queue with typed elements.
pub struct LinkedBlockingQueue<T: Send>(Arc<Queue<T>>);

impl<T: Send> Clone for LinkedBlockingQueue<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: Send> Default for LinkedBlockingQueue<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Send> LinkedBlockingQueue<T> {
    /// Construct the original dummy node, two locks and their conditions.
    pub fn new() -> Self {
        let take_lock = ReentrantLock::new();
        let put_lock = ReentrantLock::new();
        let not_empty = take_lock.new_condition();
        let not_full = put_lock.new_condition();
        let dummy = Box::into_raw(Box::new(Node::new(None)));
        Self(Arc::new(Queue {
            count: AtomicI32::new(0),
            head: UnsafeCell::new(dummy),
            last: UnsafeCell::new(dummy),
            take_lock,
            not_empty,
            put_lock,
            not_full,
        }))
    }

    /// Nonblocking capacity admission, with the original cross-lock wakeup order.
    pub fn offer(&self, value: T) -> Result<(), OfferError<T>> {
        let queue = &self.0;
        if self.size() == i32::MAX {
            return Err(OfferError::Full(value));
        }
        let node = Box::new(Node::new(Some(value)));
        let guard = match queue.put_lock.lock() {
            Ok(guard) => guard,
            Err(_) => {
                let value = node.item.into_inner().expect("new queued item");
                return Err(OfferError::MaximumLockCountExceeded(value));
            }
        };
        if self.size() == i32::MAX {
            drop(guard);
            let value = node.item.into_inner().expect("new queued item");
            return Err(OfferError::Full(value));
        }
        // Only this put lock can change the tail or its next pointer.
        unsafe {
            let node = Box::into_raw(node);
            (**queue.last.get()).next.store(node, Ordering::SeqCst);
            *queue.last.get() = node;
        }
        let previous = queue.count.fetch_add(1, Ordering::SeqCst);
        if previous + 1 < i32::MAX {
            queue.not_full.signal().expect("original putLock held");
        }
        drop(guard);
        if previous == 0 {
            queue.signal_not_empty();
        }
        Ok(())
    }

    /// Wait for and remove the oldest element.
    /// # Safety
    /// The current Thread must be an ordinary thread, without ForkJoin pool compensation.
    pub unsafe fn take_ordinary(&self) -> Result<T, TakeError> {
        Ok(unsafe { self.take_or_poll(None) }?.expect("untimed take"))
    }

    /// Timed poll after TimeUnit conversion. An expired empty queue yields None.
    /// # Safety
    /// Same current-Thread contract as take_ordinary.
    pub unsafe fn poll_ordinary(&self, nanos: i64) -> Result<Option<T>, TakeError> {
        unsafe { self.take_or_poll(Some(nanos)) }
    }

    unsafe fn take_or_poll(&self, mut timeout: Option<i64>) -> Result<Option<T>, TakeError> {
        let queue = &self.0;
        // lockInterruptibly must precede checking either queue contents or timeout.
        let guard = queue.take_lock.lock_interruptibly().map_err(|error| match error {
            InterruptibleLockError::Interrupted => TakeError::Interrupted,
            InterruptibleLockError::MaximumLockCountExceeded => TakeError::MaximumLockCountExceeded,
        })?;
        while self.size() == 0 {
            if let Some(nanos) = timeout {
                if nanos <= 0 {
                    return Ok(None);
                }
                // This condition belongs to the held takeLock, so interruption is the
                // only AQS wait exception reachable here.
                timeout = Some(queue.not_empty.await_nanos(nanos).map_err(|_| TakeError::Interrupted)?);
            } else {
                match unsafe { queue.not_empty.await_ordinary() } {
                    Ok(()) => {}
                    Err(ConditionError::Interrupted) => return Err(TakeError::Interrupted),
                    Err(ConditionError::IllegalMonitorState) => unreachable!("original takeLock held"),
                }
            }
        }
        let item = unsafe { queue.dequeue() };
        let previous = queue.count.fetch_sub(1, Ordering::SeqCst);
        if previous > 1 {
            queue.not_empty.signal().expect("original takeLock held");
        }
        drop(guard);
        if previous == i32::MAX {
            queue.signal_not_full();
        }
        Ok(Some(item))
    }

    /// Original size used by ThreadPoolExecutor's admission and lifecycle checks.
    pub fn size(&self) -> i32 {
        self.0.count.load(Ordering::SeqCst)
    }

    /// Append the count-snapshot prefix in FIFO order. An allocation failure leaves the
    /// accepted prefix in output and the remainder queued.
    pub fn drain_to(&self, output: &mut Vec<T>) -> Result<i32, DrainError> {
        let queue = &self.0;
        let guard = queue.take_lock.lock().map_err(|_| DrainError::MaximumLockCountExceeded)?;
        let limit = self.size();
        let mut drained = 0;
        let mut error = None;
        while drained < limit {
            if let Err(failure) = output.try_reserve(1) {
                error = Some(DrainError::Allocation(failure));
                break;
            }
            // takeLock covers the full snapshot prefix. Reserve before removing each item.
            output.push(unsafe { queue.dequeue() });
            drained += 1;
        }
        let signal_not_full = drained > 0 && queue.count.fetch_sub(drained, Ordering::SeqCst) == i32::MAX;
        drop(guard);
        if signal_not_full {
            queue.signal_not_full();
        }
        error.map_or(Ok(drained), Err)
    }
}

impl<T: Send + Sync> LinkedBlockingQueue<Arc<T>> {
    /// Original toArray snapshot, retaining the same identities in FIFO order.
    pub fn to_array(&self) -> Result<Vec<Arc<T>>, DrainError> {
        let queue = &self.0;
        let _put = queue.put_lock.lock().map_err(|_| DrainError::MaximumLockCountExceeded)?;
        let _take = queue.take_lock.lock().map_err(|_| DrainError::MaximumLockCountExceeded)?;
        let mut snapshot = Vec::new();
        snapshot.try_reserve_exact(self.size() as usize).map_err(DrainError::Allocation)?;
        // Both locks stabilize the nodes and their items for the lifetime-only Arc clones.
        unsafe {
            let mut node = (**queue.head.get()).next.load(Ordering::SeqCst);
            while !node.is_null() {
                snapshot.push((*(*node).item.get()).as_ref().expect("queued element").clone());
                node = (*node).next.load(Ordering::SeqCst);
            }
        }
        Ok(snapshot)
    }

    /// Remove the first identical reference, as for Runnable's inherited Object.equals.
    pub fn remove_same_reference(&self, target: &Arc<T>) -> Result<bool, TakeError> {
        let queue = &self.0;
        // Original fullyLock order: put then take. Release in reverse.
        let put = queue.put_lock.lock().map_err(|_| TakeError::MaximumLockCountExceeded)?;
        let take = queue.take_lock.lock().map_err(|_| TakeError::MaximumLockCountExceeded)?;
        unsafe {
            let mut predecessor = *queue.head.get();
            let mut node = (*predecessor).next.load(Ordering::SeqCst);
            while !node.is_null() {
                let item = &mut *(*node).item.get();
                let next = (*node).next.load(Ordering::SeqCst);
                if Arc::ptr_eq(item.as_ref().expect("queued element"), target) {
                    let removed = item.take();
                    (*predecessor).next.store(next, Ordering::SeqCst);
                    if *queue.last.get() == node {
                        *queue.last.get() = predecessor;
                    }
                    if queue.count.fetch_sub(1, Ordering::SeqCst) == i32::MAX {
                        queue.not_full.signal().expect("original putLock held");
                    }
                    drop(Box::from_raw(node));
                    drop(take);
                    drop(put);
                    // Release the removed element after leaving both locks.
                    drop(removed);
                    return Ok(true);
                }
                predecessor = node;
                node = next;
            }
        }
        Ok(false)
    }
}
