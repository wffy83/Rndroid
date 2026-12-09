// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless LongSparseArray SDK, with no APP-owned sparse arrays or algorithm.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::{ManuallyDrop, MaybeUninit}};
#[derive(Clone)]
/// Original LongSparseArray API object allocated and maintained by Framework.
pub struct LongSparseArray(SharedReference);
/// Same returned object and independent code, retired in that order.
pub struct ObjectValue { object: ManuallyDrop<Reference> }
impl ObjectValue {
    /// Borrows the original stored object without exposing sparse-array layout.
    pub fn as_reference(&self) -> &Reference { &self.object } }
impl Drop for ObjectValue { fn drop(&mut self) { unsafe { ManuallyDrop::drop(&mut self.object);  } } }
impl LongSparseArray {
    /// Calls the original empty LongSparseArray constructor.
    pub fn new() -> Result<Self, CallbackFailure> { let mut output = MaybeUninit::uninit(); unsafe {
        check(native_long_sparse_array_sdk_new(output.as_mut_ptr()))?; Ok(Self(SharedReference::from_owned(output.assume_init())))
    } }
    /// # Safety
    /// Same resident producer/canonical object and independent code; actual
    /// containing field/source stays rooted through store and release RETURN.
    pub unsafe fn put(&self, key: i64, object: Option<&Reference>) -> Result<(), CallbackFailure> {
        check(native_long_sparse_array_sdk_put(self.0.as_reference(), key, object.map_or(std::ptr::null(), |object| object)))
    }
    /// Reads the original nullable object stored for this long key.
    pub fn get(&self, key: i64) -> Result<Option<ObjectValue>, CallbackFailure> { let mut output = None; unsafe {
        check(native_long_sparse_array_sdk_get(self.0.as_reference(), key, (&mut output as *mut Option<ObjectValue>).cast(), receive))?;
    } Ok(output) }
}
// API: M:android.util.LongSparseArray#get(long)
unsafe extern "C" fn receive(output: *mut c_void, object: *const Reference) {
    *output.cast::<Option<ObjectValue>>() = object.as_ref().map(|object| ObjectValue { object: ManuallyDrop::new(object.clone()) });
}
unsafe fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(error)) }
}
extern "C" {
    fn native_long_sparse_array_sdk_new(output: *mut Reference) -> *mut c_void;
    fn native_long_sparse_array_sdk_put(value: *const Reference, key: i64, object: *const Reference) -> *mut c_void;
    fn native_long_sparse_array_sdk_get(value: *const Reference, key: i64, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void;
}
