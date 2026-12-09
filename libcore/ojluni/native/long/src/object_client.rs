// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure Long object SDK; cache/value/identity remain solely in CoreOj.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
#[derive(Clone)]
/// Canonical immutable Long API object allocated or cached by CoreOj.
pub struct Long(Reference);
impl Long {
    /// Uses the original Long.valueOf cache and allocation rules.
    pub fn value_of(value: i64) -> Result<Self, CallbackFailure> {
        Self::value_of_object(value).map(|object|Self(object.into_reference()))
    }
    /// Original valueOf with the same object's producer-issued class operations.
    /// Legacy primitive-only readers may discard only this metadata, never the object.
    pub fn value_of_object(value: i64) -> Result<native_object_sdk::Object, CallbackFailure> {
        let mut output = MaybeUninit::uninit(); unsafe {
            check(native_long_value_of_sdk(value, output.as_mut_ptr()))?; Ok(output.assume_init())
        }
    }
    /// # Safety
    /// This is the actual original Long returned from its canonical API/map.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Self { Self(value.clone()) }
    /// Borrows this same canonical Long object.
    pub fn as_reference(&self) -> &Reference { &self.0 }
    /// Reads this original object's primitive long value.
    pub fn long_value(&self) -> Result<i64, CallbackFailure> {
        let mut output = 0; unsafe { check(native_long_long_value_sdk(&self.0, &mut output))?; } Ok(output)
    }
}
unsafe fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(error)) }
}
extern "C" {
    fn native_long_value_of_sdk(value: i64, output: *mut native_object_sdk::Object) -> *mut c_void;
    fn native_long_long_value_sdk(value: *const Reference, output: *mut i64) -> *mut c_void;
}
const _:native_object_sdk::LongObjectConstructor=native_long_value_of_sdk;
