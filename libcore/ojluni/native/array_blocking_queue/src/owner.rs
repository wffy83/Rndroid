// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ArrayBlockingQueue's original bounded ring, lock and two Conditions.
//! Only the reached nonfair constructor/put/take/remainingCapacity are selected;
//! no iterator, timed offer, serialization or collection view is fabricated.
mod abi;
use abi::{Element, Outcome};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use crate::native_reentrant_lock::{Condition, ConditionError, InterruptibleLockError,
    ReentrantLock};
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard}};

struct Fields { items: Vec<Option<Element>>, take_index: usize, put_index: usize, count: usize }
struct ArrayBlockingQueue {
    lock: ReentrantLock,
    not_empty: Condition,
    not_full: Condition,
    fields: Mutex<Fields>,
}
impl ArrayBlockingQueue {
    fn new(capacity: i32) -> Result<Arc<Self>, CallbackFailure> {
        if capacity <= 0 { return Err(native_throwable_sdk::illegal_argument_message(None)); }
        // Original items allocation precedes lock = new ReentrantLock(false),
        // followed by notEmpty/newCondition and notFull/newCondition.
        let items = (0..capacity).map(|_| None).collect();
        let lock = ReentrantLock::new();
        let not_empty = lock.new_condition();
        let not_full = lock.new_condition();
        Ok(Arc::new(Self { lock, not_empty, not_full,
            fields: Mutex::new(Fields { items, take_index: 0, put_index: 0, count: 0 }) }))
    }
    fn put(&self, element: Element) -> Outcome {
        let _guard = match self.lock.lock_interruptibly() {
            Ok(guard) => guard,
            Err(InterruptibleLockError::Interrupted) => return interrupted(),
            Err(other) => return boundary(other),
        };
        loop {
            let has_capacity = {
                let fields = fields(&self.fields);
                fields.count != fields.items.len()
            };
            if has_capacity { break; }
            // Current original LogBuffer caller is an ordinary Thread, never
            // a ForkJoinWorkerThread needing managed-block compensation.
            match unsafe { self.not_full.await_ordinary() } {
                Ok(()) => {}, Err(ConditionError::Interrupted) => return interrupted(),
                Err(other) => return boundary(other),
            }
        }
        {
            let mut fields = fields(&self.fields);
            let index = fields.put_index;
            debug_assert!(fields.items[index].is_none());
            fields.items[index] = Some(element);
            fields.put_index = if index + 1 == fields.items.len() { 0 } else { index + 1 };
            fields.count += 1;
        }
        match self.not_empty.signal() { Ok(()) => success(), Err(other) => boundary(other) }
    }
    fn take(&self) -> Result<Element, Outcome> {
        let _guard = match self.lock.lock_interruptibly() {
            Ok(guard) => guard,
            Err(InterruptibleLockError::Interrupted) => return Err(interrupted()),
            Err(other) => return Err(boundary(other)),
        };
        loop {
            if fields(&self.fields).count != 0 { break; }
            match unsafe { self.not_empty.await_ordinary() } {
                Ok(()) => {}, Err(ConditionError::Interrupted) => return Err(interrupted()),
                Err(other) => return Err(boundary(other)),
            }
        }
        let element = {
            let mut fields = fields(&self.fields);
            let index = fields.take_index;
            let element = fields.items[index].take().expect("original nonempty queue item");
            fields.take_index = if index + 1 == fields.items.len() { 0 } else { index + 1 };
            fields.count -= 1;
            element
        };
        // No iterator was created by this selected consumer, so itrs is the
        // original null field; there is no fabricated iterator notification.
        self.not_full.signal().map_err(boundary)?;
        Ok(element)
    }
    fn remaining_capacity(&self) -> Result<i32, CallbackFailure> {
        let _guard = self.lock.lock().map_err(boundary_failure)?;
        let fields = fields(&self.fields);
        Ok((fields.items.len() - fields.count) as i32)
    }
}
fn success() -> Outcome { Outcome { code: 0, failure: std::ptr::null_mut() } }
fn interrupted() -> Outcome { Outcome { code: 1, failure: std::ptr::null_mut() } }
fn boundary(error: impl std::fmt::Debug) -> Outcome {
    Outcome { code: 2, failure: boundary_failure(error).into_owned_handle() }
}
fn boundary_failure(error: impl std::fmt::Debug) -> CallbackFailure {
    // Existing primitive supplies no Throwable for its unreachable maximum
    // recursion/invalid-monitor branches. Do not guess one from enum text.
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
        format!("NativeBoundary: original lock failure has no paired Throwable: {error:?}")))
}
fn fields<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// Original ArrayBlockingQueue(int) -> this(capacity, false).
/// # Safety
/// output is writable for one owned constructor reference on successful return.
// API: C:java.util.concurrent.ArrayBlockingQueue#<init>(int)
#[no_mangle]
pub unsafe extern "C" fn native_array_blocking_queue_sdk_new(capacity: i32,
    output: *mut SharedReference) -> *mut c_void {
    // API: C:java.util.concurrent.ArrayBlockingQueue#<init>(int)
    unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<ArrayBlockingQueue>()); }
    // API: C:java.util.concurrent.ArrayBlockingQueue#<init>(int)
    unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<ArrayBlockingQueue>())); }
    match ArrayBlockingQueue::new(capacity) {
        Ok(queue) => {
            output.write(unsafe { SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(queue).cast(), retain, release,
            )) });
            std::ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}
/// Original put(E), cloning the same object before queue admission.
/// # Safety
/// queue is its original issued owner; element/source stay live during retain.
// API: M:java.util.concurrent.ArrayBlockingQueue#put(E)
#[no_mangle]
pub unsafe extern "C" fn native_array_blocking_queue_sdk_put(queue: *const c_void,
    element: *const SharedReference, source: *const SharedReference) -> Outcome {
    if element.is_null() || (*element).as_reference().as_ptr().is_null() {
        return Outcome { code: 2, failure: native_throwable_sdk::null_pointer_failure().into_owned_handle() };
    }
    // Object retain has no virtual Android behavior; keep allocating code live
    // outside that retain/release, including an interrupted non-admission.
    let source = (*source).clone();
    let value = (*element).clone();
    (*queue.cast::<ArrayBlockingQueue>()).put(Element { value, source })
}
/// Original take() removes and transfers the same element under the same lock.
/// # Safety
/// queue is issued/live, and output is writable only on code-zero success.
// API: M:java.util.concurrent.ArrayBlockingQueue#take()
#[no_mangle]
pub unsafe extern "C" fn native_array_blocking_queue_sdk_take(queue: *const c_void,
    output: *mut Element) -> Outcome {
    match (*queue.cast::<ArrayBlockingQueue>()).take() {
        Ok(element) => { output.write(element); success() }, Err(outcome) => outcome,
    }
}
/// Original remainingCapacity uses the same noninterruptible lock.
/// # Safety
/// owner/output remain live for the synchronous operation.
// API: M:java.util.concurrent.ArrayBlockingQueue#remainingCapacity()
#[no_mangle]
pub unsafe extern "C" fn native_array_blocking_queue_sdk_remaining_capacity(queue: *const c_void,
    output: *mut i32) -> *mut c_void {
    match (*queue.cast::<ArrayBlockingQueue>()).remaining_capacity() {
        Ok(value) => { output.write(value); std::ptr::null_mut() }, Err(original) => original.into_owned_handle(),
    }
}
