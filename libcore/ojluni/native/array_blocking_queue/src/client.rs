// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure API client of the original shared CoreOj ArrayBlockingQueue owner.
mod abi;
pub use abi::Element;
use native_application_abi::SharedReference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
/// Selected actual interruptible operation outcomes, not class-name inference.
pub enum Error {
    /// Original interruption was consumed by lockInterruptibly/Condition.await.
    Interrupted,
    /// Same producer-owned failure, adopted once and not compressed to text.
    Original(CallbackFailure),
}
/// The same constructor-issued queue; no items/indices/conditions live in APP.
#[derive(Clone)]
pub struct ArrayBlockingQueue(SharedReference);
impl ArrayBlockingQueue {
    /// Original capacity constructor chooses the nonfair policy.
    pub fn new(capacity: i32) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_array_blocking_queue_sdk_new(capacity, output.as_mut_ptr()) };
        if failure.is_null() { Ok(Self(unsafe { output.assume_init() })) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original interruptible put. source independently leases value's code
    /// through final foreign release; the running producer has its own root.
    pub fn put(&self, value: &SharedReference, source: &SharedReference) -> Result<(), Error> {
        result(unsafe { native_array_blocking_queue_sdk_put(self.0.as_reference().as_ptr(), value, source) })
    }
    /// Original interruptible take, adopting the removed element only after
    /// successful output initialization. No caller reference survives the call.
    pub fn take(&self) -> Result<Element, Error> {
        let mut output = MaybeUninit::uninit();
        result(unsafe { native_array_blocking_queue_sdk_take(self.0.as_reference().as_ptr(), output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
    /// Original same-lock remaining-capacity query, distinct from a put.
    pub fn remaining_capacity(&self) -> Result<i32, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_array_blocking_queue_sdk_remaining_capacity(self.0.as_reference().as_ptr(), output.as_mut_ptr()) };
        if failure.is_null() { Ok(unsafe { output.assume_init() }) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
fn result(outcome: abi::Outcome) -> Result<(), Error> {
    let original = (!outcome.failure.is_null()).then(|| unsafe {
        CallbackFailure::from_owned_handle(outcome.failure) });
    match outcome.code {
        0 if original.is_none() => Ok(()),
        1 if original.is_none() => Err(Error::Interrupted),
        2 if original.is_some() => Err(Error::Original(original.unwrap())),
        _ => Err(Error::Original(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "ArrayBlockingQueue returned an invalid result")))),
    }
}
extern "C" {
    fn native_array_blocking_queue_sdk_new(capacity: i32, output: *mut SharedReference) -> *mut c_void;
    fn native_array_blocking_queue_sdk_put(queue: *const c_void, value: *const SharedReference,
        source: *const SharedReference) -> abi::Outcome;
    fn native_array_blocking_queue_sdk_take(queue: *const c_void, output: *mut Element) -> abi::Outcome;
    fn native_array_blocking_queue_sdk_remaining_capacity(queue: *const c_void, output: *mut i32) -> *mut c_void;
}
