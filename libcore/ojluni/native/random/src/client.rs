// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless client of the original per-instance java.util.Random owner.

#[cfg(not(native_framework_libcore))]
extern crate self as native_java_random_client;
#[cfg(not(native_framework_libcore))]
extern crate native_java_random_abi;

mod default_client;
use crate::native_java_random_abi as abi;
use native_handler_runtime::CallbackFailure;

/// One Java Random(long) instance; the shared owner retains its atomic seed.
pub struct JavaRandom(abi::RandomReference);
unsafe impl Send for JavaRandom {}
unsafe impl Sync for JavaRandom {}
impl JavaRandom {
    /// Adopts the existing Random representation issued by its same-platform owner.
    /// # Safety
    /// `reference` owns one live original instance and is transferred exactly once.
    pub unsafe fn from_owned(reference: abi::RandomReference) -> Self { Self(reference) }

    /// Java Random(long), including the constructor's initial seed scramble.
    pub fn new(seed: i64) -> Self {
        Self(unsafe { abi::native_java_random_create(seed) })
    }
    /// Java nextFloat on this same instance.
    pub fn next_float(&self) -> f32 {
        unsafe { (self.0.next_float)(self.0.data) }
    }
    /// Java nextInt(bound), including power-of-two and rejection paths.
    pub fn next_int(&self, bound: i32) -> Result<i32, CallbackFailure> {
        let result = unsafe { (self.0.next_int)(self.0.data, bound) };
        if result.failure.is_null() {
            Ok(result.value)
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(result.failure) })
        }
    }
}
impl Drop for JavaRandom {
    fn drop(&mut self) {
        unsafe {
            (self.0.release)(self.0.data);
        }
    }
}
