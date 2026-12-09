// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless client for the shared original nonfair SynchronousQueue used by TPE.

#[cfg(not(native_framework_libcore))]
extern crate self as native_synchronous_queue_client;

use std::{ffi::c_void, marker::PhantomData, ptr::NonNull};
extern "C" {
    fn native_synchronous_queue_create() -> *const c_void;
    fn native_synchronous_queue_offer(queue: *const c_void, item: *mut c_void) -> bool;
    fn native_synchronous_queue_receive(queue: *const c_void, timed: bool, nanos: i64, output: *mut *mut c_void) -> i32;
    fn native_synchronous_queue_release(queue: *const c_void);
}
/// Empty-capacity transfer queue; only its owner holds waiter state.
pub struct SynchronousQueue<T: Send>(NonNull<c_void>, PhantomData<T>);
unsafe impl<T: Send> Send for SynchronousQueue<T> {}
unsafe impl<T: Send> Sync for SynchronousQueue<T> {}
impl<T: Send> Default for SynchronousQueue<T> { fn default() -> Self { Self::new() } }
impl<T: Send> SynchronousQueue<T> {
    /// Original default constructor (nonfair).
    pub fn new() -> Self { Self(NonNull::new(unsafe { native_synchronous_queue_create() }.cast_mut()).unwrap(), PhantomData) }
    /// False admission returns ownership to this caller; accepted value goes to exactly one waiter.
    pub fn offer(&self, value: T) -> Result<(), T> {
        let value = Box::into_raw(Box::new(value));
        if unsafe { native_synchronous_queue_offer(self.0.as_ptr(), value.cast()) } { Ok(()) }
        else { Err(unsafe { *Box::from_raw(value) }) }
    }
    /// Ordinary Thread take/timed poll. Err is consumed interruption, never timeout.
    /// # Safety
    /// Caller is an attached ordinary Thread, not a ForkJoinWorker requiring compensation.
    pub unsafe fn receive(&self, timeout: Option<i64>) -> Result<Option<T>, Interrupted> {
        let mut value = std::ptr::null_mut();
        match native_synchronous_queue_receive(self.0.as_ptr(), timeout.is_some(), timeout.unwrap_or(0), &mut value) {
            0 => Ok(Some(*Box::from_raw(value.cast::<T>()))), 1 => Ok(None), 3 => Err(Interrupted),
            _ => unreachable!("SynchronousQueue receive"),
        }
    }
}
/// Original consumed InterruptedException, caught by ThreadPoolExecutor.getTask.
#[derive(Debug)]
pub struct Interrupted;
impl<T: Send> Drop for SynchronousQueue<T> { fn drop(&mut self) { unsafe { native_synchronous_queue_release(self.0.as_ptr()); } } }
