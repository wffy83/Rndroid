// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/*
 * Written by Doug Lea with assistance from members of JCP JSR-166
 * Expert Group and released to the public domain, as explained at
 * http://creativecommons.org/publicdomain/zero/1.0/
 */
//! SynchronousQueue(false).TransferStack for TPE offer/take/poll. No waiting producer
//! or ForkJoinWorker is admitted. Short field locks protect reference loads/CAS from Native
//! reclamation; no park, unpark or element callback occurs under them. No alternate queue.
#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

use native_thread_client::{Thread, interrupted, park_nanos, park_unmarked,
    set_current_park_blocker, yield_current};
use native_system_time::nano_time;
#[cfg(not(native_framework_libcore))]
use std::ffi::c_void;
#[cfg(native_framework_libcore)]
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
const REQUEST: i32 = 0;
const DATA: i32 = 1;
const FULFILLING: i32 = 2;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|p| p.into_inner()) }
fn same(a: &Option<Arc<Node>>, b: &Option<Arc<Node>>) -> bool {
    match (a, b) { (Some(a), Some(b)) => Arc::ptr_eq(a, b), (None, None) => true, _ => false }
}
enum Match { Pending, Cancelled, Matched(Weak<Node>, usize) }
struct Node {
    next: Mutex<Option<Arc<Node>>>,
    matched: Mutex<Match>,
    waiter: Mutex<Option<Thread>>,
    // Nonblocking offer owns the opaque item until match; only its unique receiver consumes
    // it. Neither helper nor node destruction dereferences/releases this borrowed value.
    item: usize,
    mode: i32,
}
impl Node {
    fn new(item: usize, mode: i32) -> Arc<Self> {
        Arc::new(Self { next: Mutex::new(None), matched: Mutex::new(Match::Pending),
            waiter: Mutex::new(None), item, mode })
    }
    fn next(&self) -> Option<Arc<Node>> { lock(&self.next).clone() }
    fn cas_next(&self, expected: &Option<Arc<Node>>, value: Option<Arc<Node>>) -> bool {
        let old = { let mut slot = lock(&self.next);
            if !same(&slot, expected) { return false; }
            std::mem::replace(&mut *slot, value) };
        drop(old); true
    }
    fn cancelled(&self) -> bool { matches!(*lock(&self.matched), Match::Cancelled) }
    fn result(&self) -> Option<usize> {
        match &*lock(&self.matched) {
            Match::Pending => None, Match::Cancelled => Some(0), Match::Matched(_, item) => Some(*item),
        }
    }
    fn try_cancel(&self) -> bool {
        let mut matched = lock(&self.matched);
        if !matches!(*matched, Match::Pending) { return false; }
        *matched = Match::Cancelled; true
    }
    fn try_match(&self, partner: &Arc<Node>) -> bool {
        { let mut matched = lock(&self.matched);
            match &*matched {
                Match::Cancelled => return false,
                Match::Matched(old, _) => return old.as_ptr() == Arc::as_ptr(partner),
                Match::Pending => (),
            }
            // Original match points to the fulfiller, whose next points back to this waiter.
            // Keep weak identity plus the immutable transferred value to avoid a GC-only cycle.
            *matched = Match::Matched(Arc::downgrade(partner), partner.item);
        }
        let waiter = lock(&self.waiter).clone();
        if let Some(waiter) = waiter { waiter.unpark(); }
        true
    }
    fn forget_waiter(&self) { let old = lock(&self.waiter).take(); drop(old); }
}
#[derive(Default)]
struct Stack { head: Mutex<Option<Arc<Node>>> }
impl Stack {
    fn head(&self) -> Option<Arc<Node>> { lock(&self.head).clone() }
    fn cas_head(&self, expected: &Option<Arc<Node>>, value: Option<Arc<Node>>) -> bool {
        let old = { let mut head = lock(&self.head);
            if !same(&head, expected) { return false; }
            std::mem::replace(&mut *head, value) };
        drop(old); true
    }
    fn clean(&self, node: &Arc<Node>) {
        // Admitted waiters are REQUEST nodes and have no item to clear.
        node.forget_waiter();
        let mut past = node.next();
        if let Some(next) = &past { if next.cancelled() { past = next.next(); } }
        let mut p;
        loop {
            p = self.head();
            if same(&p, &past) || p.as_ref().map_or(true, |p| !p.cancelled()) { break; }
            self.cas_head(&p, p.as_ref().unwrap().next());
        }
        while let Some(current) = p.clone() {
            if same(&p, &past) { break; }
            let next = current.next();
            if let Some(n) = next.as_ref().filter(|n| n.cancelled()) {
                current.cas_next(&next, n.next());
            } else { p = next; }
        }
    }
    fn transfer(&self, item: usize, timed: bool, mut nanos: i64) -> usize {
        let mode = if item == 0 { REQUEST } else { DATA };
        let mut node: Option<Arc<Node>> = None;
        loop {
            let head = self.head();
            if head.as_ref().map_or(true, |h| h.mode == mode) {
                if timed && nanos <= 0 {
                    if let Some(h) = head.as_ref().filter(|h| h.cancelled()) {
                        self.cas_head(&head, h.next());
                    } else { return 0; }
                } else {
                    assert_eq!(mode, REQUEST, "only nonblocking producer offer admitted");
                    let s = node.get_or_insert_with(|| Node::new(item, mode)).clone();
                    let old = std::mem::replace(&mut *lock(&s.next), head.clone()); drop(old);
                    if !self.cas_head(&head, Some(s.clone())) { continue; }
                    let deadline = if timed { nano_time().wrapping_add(nanos) } else { 0 };
                    let current = Thread::current();
                    let mut stat = -1;
                    let result = loop {
                        if let Some(result) = s.result() { break result; }
                        if timed { nanos = deadline.wrapping_sub(nano_time()); }
                        if (timed && nanos <= 0) || current.is_interrupted() {
                            if s.try_cancel() { self.clean(&s); return 0; }
                        } else if let Some(result) = s.result() { break result; }
                        else if stat <= 0 {
                            if stat < 0 && head.is_none() && same(&self.head(), &Some(s.clone())) {
                                stat = 0; yield_current();
                            } else { stat = 1; *lock(&s.waiter) = Some(current.clone()); }
                        } else if !timed {
                            // ForkJoinPool.managedBlock on the admitted ordinary TPE Thread.
                            set_current_park_blocker(self as *const Self as usize as u64);
                            while s.result().is_none() && !current.is_interrupted() { park_unmarked(); }
                            set_current_park_blocker(0);
                        } else if nanos > 1023 { park_nanos(self as *const Self as usize as u64, nanos); }
                    };
                    if stat == 1 { s.forget_waiter(); }
                    if let Some(h) = &head {
                        if same(&h.next(), &Some(s.clone())) { self.cas_head(&head, s.next()); }
                    }
                    return result;
                }
            } else if head.as_ref().unwrap().mode & FULFILLING == 0 {
                let h = head.as_ref().unwrap();
                if h.cancelled() { self.cas_head(&head, h.next()); continue; }
                // With nonblocking offers the only complementary unfulfilled node is REQUEST.
                assert_eq!(mode, DATA);
                let s = node.get_or_insert_with(|| Node::new(item, FULFILLING | mode)).clone();
                let old = std::mem::replace(&mut *lock(&s.next), head.clone()); drop(old);
                if !self.cas_head(&head, Some(s.clone())) { continue; }
                loop {
                    let next = s.next();
                    let Some(m) = &next else {
                        self.cas_head(&Some(s.clone()), None); node = None; break;
                    };
                    let after = m.next();
                    if m.try_match(&s) {
                        self.cas_head(&Some(s), after); return item;
                    }
                    s.cas_next(&next, after);
                }
            } else {
                let h = head.as_ref().unwrap();
                let next = h.next();
                if let Some(m) = &next {
                    let after = m.next();
                    if m.try_match(h) { self.cas_head(&head, after); }
                    else { h.cas_next(&next, after); }
                } else { self.cas_head(&head, None); }
            }
        }
    }

    fn receive(&self, timeout: Option<i64>) -> Result<Option<usize>, Interrupted> {
        let value = self.transfer(0, timeout.is_some(), timeout.unwrap_or(0));
        if value != 0 {
            Ok(Some(value))
        } else if interrupted() {
            Err(Interrupted)
        } else if timeout.is_some() {
            Ok(None)
        } else {
            unreachable!("take cancelled only by interrupt")
        }
    }

}

/// Original consumed InterruptedException, caught by ThreadPoolExecutor.getTask.
#[derive(Debug)]
pub(crate) struct Interrupted;

/// Empty-capacity queue. Its stack has a stable address while workers are parked on it.
#[cfg(native_framework_libcore)]
pub(crate) struct SynchronousQueue<T: Send> {
    stack: Box<Stack>,
    item: PhantomData<Mutex<T>>,
}

#[cfg(native_framework_libcore)]
impl<T: Send> SynchronousQueue<T> {
    pub(crate) fn new() -> Self {
        Self { stack: Box::default(), item: PhantomData }
    }

    pub(crate) fn offer(&self, value: T) -> Result<(), T> {
        let value = Box::into_raw(Box::new(value));
        if self.stack.transfer(value as usize, true, 0) != 0 {
            Ok(())
        } else {
            // A failed offer leaves the allocation with this producer.
            Err(unsafe { *Box::from_raw(value) })
        }
    }

    /// The caller is an ordinary Thread with the same parking contract as the pool worker.
    pub(crate) unsafe fn receive(&self, timeout: Option<i64>) -> Result<Option<T>, Interrupted> {
        self.stack.receive(timeout).map(|value| {
            // A successful match transfers the box to exactly one receiver.
            value.map(|value| unsafe { *Box::from_raw(value as *mut T) })
        })
    }
}

/// Constructs original default nonfair TransferStack; starts no thread.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_synchronous_queue_create() -> *const c_void { Arc::into_raw(Arc::new(Stack::default())).cast() }
/// # Safety
/// Live queue and nonnull owned caller item. Transfer occurs only on true; no destructor is called.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_synchronous_queue_offer(queue: *const c_void, item: *mut c_void) -> bool {
    assert!(!item.is_null()); (*queue.cast::<Stack>()).transfer(item as usize, true, 0) != 0
}
/// # Safety
/// Live queue across waiting, original ordinary Thread; output valid. 0 item, 1 timeout, 3 interrupt.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_synchronous_queue_receive(queue: *const c_void, timed: bool,
    nanos: i64, output: *mut *mut c_void) -> i32 {
    *output = std::ptr::null_mut();
    match (*queue.cast::<Stack>()).receive(timed.then_some(nanos)) {
        Ok(Some(value)) => {
            *output = value as *mut c_void;
            0
        }
        Ok(None) => 1,
        Err(Interrupted) => 3,
    }
}
/// # Safety
/// One owned queue reference; no call may outlive the last reference.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_synchronous_queue_release(queue: *const c_void) { drop(Arc::from_raw(queue.cast::<Stack>())); }
