/*
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation. Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 */
/*
 * Written by Doug Lea with assistance from members of JCP JSR-166
 * Expert Group and released to the public domain, as explained at
 * http://creativecommons.org/publicdomain/zero/1.0/
 */
//! AQS's original exclusive acquire/release, shared latch acquisition and ConditionObject.
//! Condition waits currently admit ordinary threads, not ForkJoinWorkerThreads. Throwing
//! tryAcquire callbacks are outside these selected entry points.
//! Queue references use short field locks for safe Native reclamation;
//! no callback or park/unpark runs under those locks. There is no process-global queue.

#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

#[cfg(not(native_framework_libcore))]
extern crate self as native_aqs_exclusive;

use native_thread_client::{interrupted, park, park_nanos, park_unmarked, set_current_park_blocker, Thread};
use native_system_time::nano_time;
mod exception;
use std::sync::{
    atomic::{AtomicI32, Ordering},
    Arc, Mutex, MutexGuard, Weak,
};

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
const WAITING: i32 = 1;
const COND: i32 = 2;
const CANCELLED: i32 = i32::MIN;
#[derive(Default)]
struct Links {
    prev: Option<Weak<Node>>,
    next: Option<Arc<Node>>,
}
struct Node {
    links: Mutex<Links>,
    waiter: Mutex<Option<Thread>>,
    status: AtomicI32,
    next_waiter: Mutex<Option<Arc<Node>>>,
    shared: bool,
}
impl Node {
    fn new(shared: bool) -> Arc<Self> {
        Arc::new(Self {
            links: Mutex::new(Links::default()),
            waiter: Mutex::new(None),
            status: AtomicI32::new(0),
            next_waiter: Mutex::new(None),
            shared,
        })
    }
    fn predecessor(&self) -> Option<Arc<Self>> {
        lock(&self.links)
            .prev
            .as_ref()
            .and_then(Weak::upgrade)
    }
}
#[derive(Default)]
struct Queue {
    head: Option<Arc<Node>>,
    tail: Option<Arc<Node>>,
}

/// Original per-Sync AQS state/queue and AbstractOwnableSynchronizer exclusive Thread field.
/// Embed at a stable address: LockSupport's blocker identity is this original Sync object.
pub struct Exclusive {
    state: AtomicI32,
    owner: Mutex<Option<Thread>>,
    queue: Mutex<Queue>,
}
impl Default for Exclusive {
    fn default() -> Self {
        Self::new()
    }
}
impl Exclusive {
    /// Construct the original zero state, null owner and lazily uninitialized queue.
    pub fn new() -> Self {
        Self {
            state: AtomicI32::new(0),
            owner: Mutex::new(None),
            queue: Mutex::new(Queue::default()),
        }
    }
    /// Original volatile AQS.getState, shared with the concrete Sync's policy.
    pub fn state(&self) -> i32 {
        self.state.load(Ordering::SeqCst)
    }
    /// Original volatile AQS.setState; concrete Sync decides its meaning.
    pub fn set_state(&self, state: i32) {
        self.state.store(state, Ordering::SeqCst);
    }
    /// Original compareAndSetState with volatile read/write ordering.
    pub fn compare_state(&self, expected: i32, state: i32) -> bool {
        self.state
            .compare_exchange(expected, state, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }
    /// Compare AbstractOwnableSynchronizer's actual Thread reference identity.
    pub fn is_owner(&self, thread: &Thread) -> bool {
        lock(&self.owner)
            .as_ref()
            .map_or(false, |owner| owner.as_ptr() == thread.as_ptr())
    }
    /// Set or clear the original exclusive owner reference without moving its authority.
    pub fn set_owner(&self, thread: Option<Thread>) {
        *lock(&self.owner) = thread;
    }
    /// Original nonfair reader heuristic: only an actual exclusive waiter
    /// immediately after the observed head blocks a new, nonreentrant reader.
    pub fn apparently_first_queued_is_exclusive(&self) -> bool {
        let head = lock(&self.queue).head.clone();
        let next = head.and_then(|head| lock(&head.links).next.clone());
        next.map_or(false, |next| !next.shared && lock(&next.waiter).is_some())
    }
    fn is_head(&self, node: &Arc<Node>) -> bool {
        lock(&self.queue)
            .head
            .as_ref()
            .map_or(false, |head| Arc::ptr_eq(head, node))
    }
    fn initialize_head(&self) {
        let head = Node::new(false);
        let mut queue = lock(&self.queue);
        if queue.head.is_none() {
            queue.head = Some(head.clone());
            queue.tail = Some(head);
        }
    }
    fn enqueue_once(&self, node: &Arc<Node>, current: &Thread) {
        *lock(&node.waiter) = Some(current.clone());
        let tail = lock(&self.queue).tail.clone();
        lock(&node.links).prev = tail.as_ref().map(Arc::downgrade);
        let tail = match tail {
            Some(tail) => tail,
            None => {
                self.initialize_head();
                return;
            }
        };
        let mut queue = lock(&self.queue);
        if queue
            .tail
            .as_ref()
            .map_or(false, |value| Arc::ptr_eq(value, &tail))
        {
            queue.tail = Some(node.clone());
            lock(&tail.links).next = Some(node.clone());
        } else {
            lock(&node.links).prev = None;
        }
    }
    fn set_head(&self, node: &Arc<Node>, predecessor: &Arc<Node>) {
        let mut queue = lock(&self.queue);
        lock(&node.links).prev = None;
        queue.head = Some(node.clone());
        lock(&predecessor.links).next = None;
        *lock(&node.waiter) = None;
    }
    fn signal_next(&self) {
        let head = lock(&self.queue).head.clone();
        let next = head.and_then(|head| lock(&head.links).next.clone());
        if let Some(next) = next {
            if next.status.load(Ordering::SeqCst) != 0 {
                next.status.fetch_and(!WAITING, Ordering::SeqCst);
                let waiter = lock(&next.waiter).clone();
                if let Some(waiter) = waiter {
                    waiter.unpark();
                }
            }
        }
    }
    fn signal_next_if_shared(&self, head: &Arc<Node>) {
        let next = lock(&head.links).next.clone();
        if let Some(next) = next {
            if next.shared && next.status.load(Ordering::SeqCst) != 0 {
                next.status.fetch_and(!WAITING, Ordering::SeqCst);
                let waiter = lock(&next.waiter).clone();
                if let Some(waiter) = waiter { waiter.unpark(); }
            }
        }
    }
    /// Public AQS.acquire's first try, followed by the original queued acquisition loop.
    /// The selected NonfairSync.tryAcquire cannot fail exceptionally or be interrupted out.
    pub fn acquire(&self, mut try_acquire: impl FnMut() -> bool) {
        if try_acquire() {
            return;
        }
        self.acquire_queued(None, false, false, try_acquire);
    }
    /// Original noninterruptible acquire/acquireShared for a concrete Sync
    /// whose tryAcquire can throw. Both modes use this same original queue;
    /// a thrown attempt cancels membership and restores consumed interruption.
    pub fn acquire_fallible<E>(&self, shared: bool,
        mut try_acquire: impl FnMut() -> Result<bool, E>) -> Result<(), E> {
        if try_acquire()? { return Ok(()); }
        self.acquire_queued_deadline_result(None, false, shared, None, try_acquire).map(|_| ())
    }
    /// Original acquireInterruptibly: consume interruption before even trying acquisition.
    /// Returns false on interruption, after cancelling and unlinking the queued attempt.
    pub fn acquire_interruptibly(&self, mut try_acquire: impl FnMut() -> bool) -> bool {
        if interrupted() {
            return false;
        }
        try_acquire() || self.acquire_queued(None, true, false, try_acquire)
    }
    /// Original AQS.acquireSharedInterruptibly: interrupt before the first try, then queue a
    /// SharedNode. Successful shared head promotion wakes the next shared waiter.
    pub fn acquire_shared_interruptibly(&self, mut try_acquire_shared: impl FnMut() -> bool)
        -> Result<(), native_thread_client::UncaughtFailure> {
        if interrupted() { return Err(exception::interrupted()); }
        if try_acquire_shared() || self.acquire_queued(None, true, true, try_acquire_shared) {
            Ok(())
        } else {
            Err(exception::interrupted())
        }
    }
    /// Original tryAcquireSharedNanos: interrupt check, immediate try, nonpositive timeout,
    /// then the SAME shared queue with the original wrapping System.nanoTime deadline.
    pub fn try_acquire_shared_nanos(&self, nanos: i64,
        mut try_acquire_shared: impl FnMut() -> bool)
        -> Result<bool, native_thread_client::UncaughtFailure> {
        if interrupted() { return Err(exception::interrupted()); }
        if try_acquire_shared() { return Ok(true); }
        if nanos <= 0 { return Ok(false); }
        let deadline = nano_time().wrapping_add(nanos);
        match self.acquire_queued_deadline(None, true, true, Some(deadline), try_acquire_shared) {
            1 => Ok(true),
            0 => Ok(false),
            _ => Err(exception::interrupted()),
        }
    }
    // Topology edits are serialized only for Native reference reclamation. This is the
    // original tail-to-head cleanQueue unlink, not a replacement logical lock or wait queue.
    // No policy callback, Thread interrupt, or park/unpark executes under the topology lock.
    fn clean_queue(&self) {
        let mut signal_head = false;
        {
            let mut queue = lock(&self.queue);
            let mut successor: Option<Arc<Node>> = None;
            let mut cursor = queue.tail.clone();
            while let Some(node) = cursor {
                let predecessor = match node.predecessor() {
                    Some(value) => value,
                    None => break,
                };
                if node.status.load(Ordering::SeqCst) < 0 {
                    if let Some(next) = &successor {
                        lock(&next.links).prev = Some(Arc::downgrade(&predecessor));
                    } else {
                        queue.tail = Some(predecessor.clone());
                    }
                    lock(&predecessor.links).next = successor.clone();
                    signal_head |= predecessor.predecessor().is_none();
                    // No iterator exposes cancelled nodes; sever retained forward references.
                    lock(&node.links).next = None;
                } else {
                    successor = Some(node);
                }
                cursor = Some(predecessor);
            }
        }
        if signal_head { self.signal_next(); }
    }
    fn cancel_acquire(&self, node: &Arc<Node>) {
        *lock(&node.waiter) = None;
        node.status.store(CANCELLED, Ordering::SeqCst);
        if node.predecessor().is_some() {
            self.clean_queue();
        }
    }
    fn acquire_queued(&self, node: Option<Arc<Node>>, interruptible: bool, shared: bool,
        try_acquire: impl FnMut() -> bool) -> bool {
        self.acquire_queued_deadline(node, interruptible, shared, None, try_acquire) > 0
    }
    fn acquire_queued_deadline(&self, mut node: Option<Arc<Node>>, interruptible: bool,
        shared: bool, deadline: Option<i64>, mut try_acquire: impl FnMut() -> bool) -> i32 {
        match self.acquire_queued_deadline_result(node.take(), interruptible, shared, deadline,
            || Ok::<_, std::convert::Infallible>(try_acquire())) {
            Ok(value) => value, Err(impossible) => match impossible {},
        }
    }
    fn acquire_queued_deadline_result<E>(&self, mut node: Option<Arc<Node>>, interruptible: bool,
        shared: bool, deadline: Option<i64>, mut try_acquire: impl FnMut() -> Result<bool, E>) -> Result<i32, E> {
        let current = Thread::current();
        let mut first = false;
        let mut was_interrupted = false;
        let mut spins = 0_u8;
        let mut post_spins = 0_u8;
        loop {
            let predecessor = node.as_ref().and_then(|n| n.predecessor());
            if !first {
                if let Some(pred) = &predecessor {
                    first = self.is_head(pred);
                    if !first && pred.status.load(Ordering::SeqCst) < 0 {
                        self.clean_queue();
                        continue;
                    }
                    if !first && pred.predecessor().is_none() {
                        std::hint::spin_loop();
                        continue;
                    }
                }
            }
            let acquired = if first || predecessor.is_none() {
                match try_acquire() { Ok(acquired) => acquired, Err(error) => {
                    if let Some(node) = &node { self.cancel_acquire(node); }
                    if was_interrupted && !interruptible {
                        let failure = current.interrupt();
                        assert!(failure.payload.is_null(), "self interrupt is non-throwing");
                    }
                    return Err(error);
                } }
            } else { false };
            if acquired {
                if first {
                    let promoted = node.as_ref().unwrap();
                    self.set_head(promoted, predecessor.as_ref().unwrap());
                    if shared { self.signal_next_if_shared(promoted); }
                    if was_interrupted {
                        // Thread self-interrupt skips external blocker callbacks in the original
                        // owner; the selected self operation cannot produce a failure payload.
                        let failure = current.interrupt();
                        assert!(failure.payload.is_null(), "self interrupt is non-throwing");
                    }
                }
                return Ok(1);
            }
            match &node {
                None => node = Some(Node::new(shared)), // retry acquisition before enqueue
                Some(node) if predecessor.is_none() => self.enqueue_once(node, &current),
                Some(_) if first && spins != 0 => {
                    spins -= 1;
                    std::hint::spin_loop();
                }
                Some(node) if node.status.load(Ordering::SeqCst) == 0 => {
                    node.status.store(WAITING, Ordering::SeqCst);
                }
                Some(node) => {
                    post_spins = post_spins.wrapping_shl(1) | 1;
                    spins = post_spins;
                    let blocker = self as *const Self as usize as u64;
                    if let Some(deadline) = deadline {
                        let nanos = deadline.wrapping_sub(nano_time());
                        if nanos <= 0 {
                            self.cancel_acquire(node);
                            return Ok(0);
                        }
                        park_nanos(blocker, nanos);
                    } else {
                        park(blocker);
                    }
                    node.status.store(0, Ordering::Relaxed); // original clearStatus (opaque)
                    was_interrupted |= interrupted();
                    if was_interrupted && interruptible {
                        self.cancel_acquire(node);
                        return Ok(-1);
                    }
                }
            }
        }
    }
    /// Original release: a thrown tryRelease propagates; only a full release signals head.next.
    pub fn release<E>(&self, try_release: impl FnOnce() -> Result<bool, E>) -> Result<(), E> {
        if try_release()? {
            self.signal_next();
        }
        Ok(())
    }
    /// Original releaseShared, used by CountDownLatch.Sync. The concrete Sync owns its
    /// count/CAS policy; only a successful release signals the same original head.next.
    /// Shared waiters acquire through acquire_shared_interruptibly and propagate at head.
    pub fn release_shared(&self, try_release_shared: impl FnOnce() -> bool) -> bool {
        if try_release_shared() {
            self.signal_next();
            true
        } else { false }
    }
    fn enqueue_condition(&self, node: &Arc<Node>) {
        // Original enqueue retries until this ConditionNode is on the sync queue.
        let uninitialized = lock(&self.queue).tail.is_none();
        if uninitialized { self.initialize_head(); }
        let predecessor = {
            let mut queue = lock(&self.queue);
            let predecessor = queue.tail.as_ref().unwrap().clone();
            lock(&node.links).prev = Some(Arc::downgrade(&predecessor));
            queue.tail = Some(node.clone());
            lock(&predecessor.links).next = Some(node.clone());
            predecessor
        };
        if predecessor.status.load(Ordering::SeqCst) < 0 {
            let waiter = lock(&node.waiter).clone();
            if let Some(waiter) = waiter {
                waiter.unpark();
            }
        }
    }
    fn is_enqueued(&self, node: &Arc<Node>) -> bool {
        let queue = lock(&self.queue);
        let mut cursor = queue.tail.clone();
        while let Some(candidate) = cursor {
            if Arc::ptr_eq(&candidate, node) { return true; }
            cursor = candidate.predecessor();
        }
        false
    }
}

#[derive(Default)]
struct ConditionQueue {
    first: Option<Arc<Node>>,
    last: Option<Arc<Node>>,
}
/// Original per-ConditionObject queue, owned by one Sync. Its owner must remain live and
/// all list operations run while that Sync is held, except the waiting node's atomic status.
#[derive(Default)]
pub struct Condition {
    queue: Mutex<ConditionQueue>,
}
impl Condition {
    /// Transfers the oldest not-cancelled waiter to the owning Sync queue.
    /// The caller checks isHeldExclusively before calling, including when this list is empty.
    pub fn signal(&self, sync: &Exclusive) {
        self.do_signal(sync, false);
    }
    /// Transfers all eligible condition waiters in original FIFO order; caller owns the Sync.
    pub fn signal_all(&self, sync: &Exclusive) {
        self.do_signal(sync, true);
    }
    fn do_signal(&self, sync: &Exclusive, all: bool) {
        loop {
            let first = {
                let mut queue = lock(&self.queue);
                let first = match queue.first.take() {
                    Some(first) => first,
                    None => return,
                };
                queue.first = lock(&first.next_waiter).clone();
                if queue.first.is_none() { queue.last = None; }
                first
            };
            if first.status.fetch_and(!COND, Ordering::SeqCst) & COND != 0 {
                sync.enqueue_condition(&first);
                if !all { return; }
            }
        }
    }
    fn unlink_cancelled_waiters(&self, node: &Arc<Node>) {
        let mut queue = lock(&self.queue);
        if lock(&node.next_waiter).is_none()
            && !queue.last.as_ref().map_or(false, |last| Arc::ptr_eq(last, node)) {
            return;
        }
        let mut cursor = queue.first.clone();
        let mut trail: Option<Arc<Node>> = None;
        while let Some(waiter) = cursor {
            let next = lock(&waiter.next_waiter).clone();
            if waiter.status.load(Ordering::SeqCst) & COND == 0 {
                *lock(&waiter.next_waiter) = None;
                if let Some(previous) = &trail {
                    *lock(&previous.next_waiter) = next.clone();
                } else {
                    queue.first = next.clone();
                }
                if next.is_none() { queue.last = trail.clone(); }
            } else {
                trail = Some(waiter);
            }
            cursor = next;
        }
    }
    fn enable_wait<E>(&self, sync: &Exclusive,
        release: impl FnOnce(i32) -> Result<bool, i32>,
        illegal_monitor: impl Fn() -> E) -> Result<(Arc<Node>, i32), E> {
        let current = Thread::current();
        let node = Node::new(false);
        if !sync.is_owner(&current) {
            node.status.store(CANCELLED, Ordering::SeqCst);
            return Err(illegal_monitor());
        }
        *lock(&node.waiter) = Some(current);
        node.status.store(COND | WAITING, Ordering::Relaxed);
        {
            let mut queue = lock(&self.queue);
            if let Some(last) = &queue.last {
                *lock(&last.next_waiter) = Some(node.clone());
            } else {
                queue.first = Some(node.clone());
            }
            queue.last = Some(node.clone());
        }
        let saved = sync.state();
        match release(saved) {
            Ok(true) => sync.signal_next(),
            _ => {
                node.status.store(CANCELLED, Ordering::SeqCst);
                return Err(illegal_monitor());
            }
        }
        Ok((node, saved))
    }
    /// Original untimed ConditionObject.await on a non-ForkJoinWorkerThread. Returns 3 for
    /// InterruptedException (with the lock reacquired), or 2 for IllegalMonitorStateException.
    /// Concrete NonfairSync callbacks release/reacquire the entire saved hold count.
    pub fn await_ordinary(&self, sync: &Exclusive,
        release: impl FnOnce(i32) -> Result<bool, i32>,
        mut try_acquire: impl FnMut(i32) -> bool) -> i32 {
        if interrupted() { return 3; }
        let (node, saved) = match self.enable_wait(sync, release, || 2) {
            Ok(wait) => wait, Err(code) => return code,
        };
        let current = Thread::current();
        set_current_park_blocker(self as *const Self as usize as u64);
        let mut was_interrupted = false;
        let mut cancelled = false;
        while !(node.predecessor().is_some() && sync.is_enqueued(&node)) {
            was_interrupted |= interrupted();
            if was_interrupted {
                cancelled = node.status.fetch_and(!COND, Ordering::SeqCst) & COND != 0;
                if cancelled { break; }
            } else if node.status.load(Ordering::SeqCst) & COND != 0 {
                // ForkJoinPool.managedBlock's original unmanagedBlock branch for ordinary
                // fixed-pool workers: ConditionNode.block/isReleasable. No compensating pool.
                while node.status.load(Ordering::SeqCst) > WAITING && !current.is_interrupted() {
                    park_unmarked();
                }
            } else {
                std::hint::spin_loop();
            }
        }
        set_current_park_blocker(0);
        node.status.store(0, Ordering::Relaxed);
        sync.acquire_queued(Some(node.clone()), false, false, || try_acquire(saved));
        if was_interrupted {
            if cancelled {
                self.unlink_cancelled_waiters(&node);
                return 3;
            }
            let failure = current.interrupt();
            assert!(failure.payload.is_null(), "self interrupt is non-throwing");
        }
        0
    }
    /// Original ConditionObject.awaitNanos, including reacquisition before interruption or
    /// timeout reporting. No ForkJoin compensation is used by this original timed entry.
    pub fn await_nanos(&self, sync: &Exclusive, timeout: i64,
        release: impl FnOnce(i32) -> Result<bool, i32>,
        mut try_acquire: impl FnMut(i32) -> bool) -> Result<i64, native_thread_client::UncaughtFailure> {
        if interrupted() { return Err(exception::interrupted()); }
        let (node, saved) = self.enable_wait(sync, release, exception::illegal_monitor)?;
        let deadline = nano_time().wrapping_add(timeout.max(0));
        let mut cancelled = false;
        let mut was_interrupted = false;
        while !(node.predecessor().is_some() && sync.is_enqueued(&node)) {
            was_interrupted |= interrupted();
            let nanos = if was_interrupted { 0 } else { deadline.wrapping_sub(nano_time()) };
            if was_interrupted || nanos <= 0 {
                cancelled = node.status.fetch_and(!COND, Ordering::SeqCst) & COND != 0;
                if cancelled { break; }
            } else {
                park_nanos(self as *const Self as usize as u64, nanos);
            }
        }
        node.status.store(0, Ordering::Relaxed);
        sync.acquire_queued(Some(node.clone()), false, false, || try_acquire(saved));
        if cancelled {
            self.unlink_cancelled_waiters(&node);
            if was_interrupted { return Err(exception::interrupted()); }
        } else if was_interrupted {
            let failure = Thread::current().interrupt();
            assert!(failure.payload.is_null(), "self interrupt is non-throwing");
        }
        let remaining = deadline.wrapping_sub(nano_time());
        Ok(if remaining <= timeout { remaining } else { i64::MIN })
    }
}
