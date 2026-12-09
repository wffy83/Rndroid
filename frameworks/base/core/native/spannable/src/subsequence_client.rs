// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless subSequence projection; does not rebuild or copy the original text.
use super::CharSequence;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
impl CharSequence {
    /// Original virtual subSequence and original owned result/source.
    pub fn sub_sequence(&self, start: i32, end: i32) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_char_sequence_sdk_sub_sequence(
                input: *const Reference,
                start: i32,
                end: i32,
                output: *mut Reference,
            ) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        let failure = unsafe {
            native_char_sequence_sdk_sub_sequence(self.as_reference(), start, end, output.as_mut_ptr())
        };
        if failure.is_null() {
            Ok(unsafe { Self::from_reference(output.assume_init()) })
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}
